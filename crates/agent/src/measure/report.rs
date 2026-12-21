//! Platform-independent measurement sample and report formatter shared by macOS and Windows.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Per-core-type CPU and energy counters (populated on Apple Silicon, `None` elsewhere).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoreCounters {
    pub cpu_ns: u64,
    pub p_cpu_ns: u64,
    pub instructions: u64,
    pub cycles: u64,
    pub p_cycles: u64,
    pub energy_nj: u64,
}

/// Point-in-time snapshot of process CPU, threads, compositor CPU and frame/poll counters.
#[derive(Clone, Debug)]
pub struct Sample {
    pub at: Instant,
    pub user: Duration,
    pub system: Duration,
    pub cores: Option<CoreCounters>,
    pub threads: BTreeMap<String, Duration>,
    pub compositor: Option<f64>,
    pub frames: u64,
    pub skipped: u64,
    pub intervals: u64,
    pub late: u64,
    pub gpu_ns: u64,
    pub gpu_frames: u64,
    pub full_polls: u64,
    pub number_polls: u64,
}

/// Static metadata framing one rendered measurement report.
pub struct ReportContext<'a> {
    pub warmup: f64,
    pub measure: f64,
    pub machine: &'a str,
    pub setup: &'a [String],
    pub compositor_label: &'a str,
}

pub const fn build_kind() -> &'static str {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
}

/// Sums thread CPU durations by name, mapping empty names to `"other"`.
pub fn aggregate_threads(
    raw: impl IntoIterator<Item = (String, Duration)>,
) -> BTreeMap<String, Duration> {
    let mut threads = BTreeMap::new();
    for (name, time) in raw {
        let name = if name.is_empty() {
            "other".into()
        } else {
            name
        };
        *threads.entry(name).or_default() += time;
    }
    threads
}

/// Formats the main measurement body between samples `a` and `b`.
pub fn render(a: &Sample, b: &Sample, ctx: &ReportContext<'_>) -> String {
    let secs = (b.at - a.at).as_secs_f64();
    let rate = |d: Duration| format!("{:.1} ms/s", d.as_secs_f64() * 1e3 / secs);
    let user = b.user.saturating_sub(a.user);
    let system = b.system.saturating_sub(a.system);
    let total = (b.user + b.system).saturating_sub(a.user + a.system);
    let mut lines = vec![
        format!(
            "# agent · warmup {} s · measure {} s",
            ctx.warmup, ctx.measure
        ),
        format!("machine: {}", ctx.machine),
        ctx.setup.join("\n"),
        format!(
            "agent CPU: {} (user {}, system {})",
            rate(total),
            rate(user),
            rate(system)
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
    let other = total.saturating_sub(named.iter().map(|(_, t)| *t).sum());
    let threads: Vec<String> = named
        .iter()
        .map(|(name, t)| format!("{name} {}", rate(*t)))
        .chain([format!("other {}", rate(other))])
        .collect();
    lines.push(format!("threads: {}", threads.join(" · ")));
    lines.push(cores(
        a.cores.zip(b.cores),
        secs,
        b.frames.saturating_sub(a.frames),
    ));
    lines.push(format!(
        "window polls: full {:.1}/s · numbers only {:.1}/s",
        b.full_polls.saturating_sub(a.full_polls) as f64 / secs,
        b.number_polls.saturating_sub(a.number_polls) as f64 / secs
    ));
    lines.push(format!(
        "{} CPU: {}",
        ctx.compositor_label,
        b.compositor
            .zip(a.compositor)
            .map_or("n/a".into(), |(b, a)| format!(
                "{:.1} ms/s",
                (b - a) * 1e3 / secs
            ))
    ));
    let gpu_frames = b.gpu_frames.saturating_sub(a.gpu_frames).max(1);
    lines.push(format!(
        "frames: {:.1}/s · skipped (no free surface) {} · GPU per frame mean {:.3} ms",
        b.frames.saturating_sub(a.frames) as f64 / secs,
        b.skipped.saturating_sub(a.skipped),
        b.gpu_ns.saturating_sub(a.gpu_ns) as f64 / 1e6 / gpu_frames as f64
    ));
    let intervals = b.intervals.saturating_sub(a.intervals).max(1);
    let late = b.late.saturating_sub(a.late);
    lines.push(format!(
        "commit intervals >= 1.5 frames: {late} of {intervals} ({:.2}%)",
        late as f64 * 100.0 / intervals as f64
    ));
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// The agent's CPU time by core type: the same work takes longer on a core clocked lower, so ms/s
/// alone does not compare runs taken while the machine was idle and busy; instructions do.
pub fn cores(counters: Option<(CoreCounters, CoreCounters)>, secs: f64, frames: u64) -> String {
    let Some((a, b)) = counters else {
        return "cores: n/a".into();
    };
    let rate = |b: u64, a: u64| b.saturating_sub(a) as f64 / secs;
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
            b.instructions.saturating_sub(a.instructions) as f64 / 1e6 / n as f64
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

/// Formats the premultiplied-alpha surface check result line.
pub fn format_surface_check(checked: Option<(u64, u64)>) -> String {
    match checked {
        Some((translucent, over)) => format!(
            "surface on screen: translucent pixels {translucent}, colour above alpha {over} ({:.2}%)\n",
            over as f64 * 100.0 / translucent.max(1) as f64
        ),
        None => "surface on screen: not checked\n".into(),
    }
}

/// Formats the whole-run pause acceptance summary and timestamped event log.
pub fn format_pauses(paused_ticks: u64, paused_frames: u64, events: &[String]) -> String {
    let mut text = format!(
        "pausing (whole run): ticks while paused {paused_ticks} · frames while paused {paused_frames}\n"
    );
    for line in events {
        text.push_str(&format!("  {line}\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Sample, Sample) {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(10);
        let a = Sample {
            at: t0,
            user: Duration::from_millis(100),
            system: Duration::from_millis(50),
            cores: Some(CoreCounters {
                cpu_ns: 150_000_000,
                p_cpu_ns: 20_000_000,
                instructions: 500_000_000,
                cycles: 300_000_000,
                p_cycles: 60_000_000,
                energy_nj: 100_000_000,
            }),
            threads: aggregate_threads([
                ("main".into(), Duration::from_millis(40)),
                (String::new(), Duration::from_millis(10)),
                ("render".into(), Duration::from_millis(80)),
                ("windows".into(), Duration::from_millis(20)),
            ]),
            compositor: Some(12.50),
            frames: 60,
            skipped: 1,
            intervals: 59,
            late: 0,
            gpu_ns: 30_000_000,
            gpu_frames: 60,
            full_polls: 2,
            number_polls: 20,
        };
        let b = Sample {
            at: t1,
            user: Duration::from_millis(320),
            system: Duration::from_millis(130),
            cores: Some(CoreCounters {
                cpu_ns: 450_000_000,
                p_cpu_ns: 32_500_000,
                instructions: 1_250_000_000,
                cycles: 750_000_000,
                p_cycles: 100_000_000,
                energy_nj: 550_000_000,
            }),
            threads: aggregate_threads([
                ("main".into(), Duration::from_millis(65)),
                ("other".into(), Duration::from_millis(15)),
                ("render".into(), Duration::from_millis(260)),
                ("windows".into(), Duration::from_millis(70)),
            ]),
            compositor: Some(12.92),
            frames: 360,
            skipped: 3,
            intervals: 359,
            late: 2,
            gpu_ns: 210_000_000,
            gpu_frames: 360,
            full_polls: 5,
            number_polls: 120,
        };
        (a, b)
    }

    #[test]
    fn shared_report_matches_exact_mac_layout_byte_for_byte() {
        let (a, b) = pair();
        let setup = vec![
            "snow: medium (8000 flakes) · wind calm · 30 fps · dock support off".to_owned(),
            "screen 1512x982 pt @2x · max 120 fps · commit phase +3 ms".to_owned(),
        ];
        let mut full = render(
            &a,
            &b,
            &ReportContext {
                warmup: 2.0,
                measure: 10.0,
                machine: "Apple M3 · macOS 15.3 · release build · power: Now drawing from 'AC Power'",
                setup: &setup,
                compositor_label: "WindowServer",
            },
        );
        full.push_str(&format_surface_check(Some((12_345, 0))));
        full.push_str(&format_pauses(
            4,
            0,
            &[
                "    1.20 s  paused".to_owned(),
                "    2.40 s  resumed".to_owned(),
            ],
        ));

        let expected = "\
# agent · warmup 2 s · measure 10 s
machine: Apple M3 · macOS 15.3 · release build · power: Now drawing from 'AC Power'
snow: medium (8000 flakes) · wind calm · 30 fps · dock support off
screen 1512x982 pt @2x · max 120 fps · commit phase +3 ms
agent CPU: 30.0 ms/s (user 22.0 ms/s, system 8.0 ms/s)
threads: main 2.5 ms/s · render 18.0 ms/s · windows 5.0 ms/s · other 4.5 ms/s
cores: P 1.25 ms/s at 3.20 GHz · E 28.8 ms/s at 1.43 GHz · instructions 75.0 M/s, 2.500 M per frame · energy 45.0 mW
window polls: full 0.3/s · numbers only 10.0/s
WindowServer CPU: 42.0 ms/s
frames: 30.0/s · skipped (no free surface) 2 · GPU per frame mean 0.600 ms
commit intervals >= 1.5 frames: 2 of 300 (0.67%)
surface on screen: translucent pixels 12345, colour above alpha 0 (0.00%)
pausing (whole run): ticks while paused 4 · frames while paused 0
      1.20 s  paused
      2.40 s  resumed
";
        assert_eq!(full, expected);
    }

    #[test]
    fn shared_report_formats_windows_layout_with_na_cores_and_dwm() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(10);
        let a = Sample {
            at: t0,
            user: Duration::from_millis(50),
            system: Duration::from_millis(20),
            cores: None,
            threads: aggregate_threads([
                ("mistle-render".into(), Duration::from_millis(40)),
                ("mistle-tracking".into(), Duration::from_millis(10)),
                ("other".into(), Duration::from_millis(5)),
            ]),
            compositor: None,
            frames: 30,
            skipped: 0,
            intervals: 29,
            late: 0,
            gpu_ns: 15_000_000,
            gpu_frames: 30,
            full_polls: 1,
            number_polls: 10,
        };
        let b = Sample {
            at: t1,
            user: Duration::from_millis(200),
            system: Duration::from_millis(70),
            cores: None,
            threads: aggregate_threads([
                ("mistle-render".into(), Duration::from_millis(160)),
                ("mistle-tracking".into(), Duration::from_millis(40)),
                ("other".into(), Duration::from_millis(15)),
            ]),
            compositor: None,
            frames: 330,
            skipped: 1,
            intervals: 329,
            late: 0,
            gpu_ns: 165_000_000,
            gpu_frames: 330,
            full_polls: 2,
            number_polls: 60,
        };
        let mut text = render(
            &a,
            &b,
            &ReportContext {
                warmup: 2.0,
                measure: 10.0,
                machine: "AMD Ryzen 7 · Windows 11 (build 26100) · release build · power: AC",
                setup: &[],
                compositor_label: "DWM",
            },
        );
        text.push_str(&format_surface_check(None));
        text.push_str(&format_pauses(0, 0, &[]));

        let expected = "\
# agent · warmup 2 s · measure 10 s
machine: AMD Ryzen 7 · Windows 11 (build 26100) · release build · power: AC

agent CPU: 20.0 ms/s (user 15.0 ms/s, system 5.0 ms/s)
threads: mistle-render 12.0 ms/s · mistle-tracking 3.0 ms/s · other 5.0 ms/s
cores: n/a
window polls: full 0.1/s · numbers only 5.0/s
DWM CPU: n/a
frames: 30.0/s · skipped (no free surface) 1 · GPU per frame mean 0.500 ms
commit intervals >= 1.5 frames: 0 of 300 (0.00%)
surface on screen: not checked
pausing (whole run): ticks while paused 0 · frames while paused 0
";
        assert_eq!(text, expected);
    }

    #[test]
    fn cores_and_surface_check_handle_zero_denominators() {
        let zero = CoreCounters::default();
        assert_eq!(cores(None, 10.0, 300), "cores: n/a");
        assert_eq!(
            cores(Some((zero, zero)), 10.0, 0),
            "cores: P 0.00 ms/s at - · E 0.0 ms/s at - · instructions 0.0 M/s, - M per frame · energy 0.0 mW"
        );
        assert_eq!(
            format_surface_check(Some((0, 0))),
            "surface on screen: translucent pixels 0, colour above alpha 0 (0.00%)\n"
        );
        assert_eq!(
            format_surface_check(Some((200, 3))),
            "surface on screen: translucent pixels 200, colour above alpha 3 (1.50%)\n"
        );
    }
}
