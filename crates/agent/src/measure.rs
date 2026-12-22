//! Measures the running agent over a window of time, prints a report and exits.

pub mod report;

#[cfg(any(target_os = "macos", windows, test))]
fn write_report(path: Option<&str>, text: &str) -> Result<(), String> {
    let Some(path) = path else {
        return Ok(());
    };
    std::fs::write(path, text).map_err(|err| format!("write report {path}: {err}"))
}

#[cfg(target_os = "macos")]
mod mac {
    use std::process::Command;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

    use platform_mac::stats::{
        CHECK_SURFACE, COUNTERS, CoreCounters as MacCoreCounters, EVENTS, SETUP, SURFACE_CHECK,
        core_counters, process_cpu, thread_cpu,
    };

    use super::report::{
        self, CoreCounters, ReportContext, Sample, aggregate_threads, build_kind, format_pauses,
        format_surface_check,
    };

    fn map_cores(c: MacCoreCounters) -> CoreCounters {
        CoreCounters {
            cpu_ns: c.cpu_ns,
            p_cpu_ns: c.p_cpu_ns,
            instructions: c.instructions,
            cycles: c.cycles,
            p_cycles: c.p_cycles,
            energy_nj: c.energy_nj,
        }
    }

    fn sample(window_server: &str) -> Sample {
        let (user, system) = process_cpu();
        Sample {
            at: Instant::now(),
            user,
            system,
            cores: core_counters().map(map_cores),
            threads: aggregate_threads(thread_cpu()),
            compositor: cpu_secs(window_server),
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

    pub fn spawn(warmup: f64, measure: f64, report_path: Option<String>) {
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
            if let Err(err) = super::write_report(report_path.as_deref(), &text) {
                eprintln!("{err}");
                std::process::exit(1);
            }
            std::process::exit(0);
        });
    }

    fn render(a: &Sample, b: &Sample, warmup: f64, measure: f64) -> String {
        let machine = format!(
            "{} · macOS {} · {} build · power: {}",
            output("sysctl", &["-n", "machdep.cpu.brand_string"]),
            output("sw_vers", &["-productVersion"]),
            build_kind(),
            output("pmset", &["-g", "ps"])
                .lines()
                .next()
                .unwrap_or_default()
        );
        let setup = SETUP.lock().unwrap_or_else(|e| e.into_inner()).clone();
        report::render(
            a,
            b,
            &ReportContext {
                warmup,
                measure,
                machine: &machine,
                setup: &setup,
                compositor_label: "WindowServer",
            },
        )
    }

    /// Asks the render thread to check the surface on screen and waits for its answer.
    fn surface_check() -> String {
        *SURFACE_CHECK.lock().unwrap_or_else(|e| e.into_inner()) = None;
        CHECK_SURFACE.store(true, Relaxed);
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(50));
            if let Some(counts) = *SURFACE_CHECK.lock().unwrap_or_else(|e| e.into_inner()) {
                return format_surface_check(Some(counts));
            }
        }
        format_surface_check(None)
    }

    /// The acceptance check for pausing: no frame may be committed while a screen is paused.
    fn pauses() -> String {
        let log = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        format_pauses(
            COUNTERS.paused_ticks.load(Relaxed),
            COUNTERS.paused_frames.load(Relaxed),
            &log,
        )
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

    #[cfg(test)]
    mod tests {
        use std::collections::BTreeMap;

        use super::*;

        fn fixed_samples() -> (Sample, Sample) {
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
                threads: BTreeMap::from([
                    ("main".into(), Duration::from_millis(40)),
                    ("other".into(), Duration::from_millis(10)),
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
                threads: BTreeMap::from([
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
        fn mac_report_text_is_pinned_for_fixed_samples() {
            let (a, b) = fixed_samples();
            let text = render(&a, &b, 2.0, 10.0);
            let lines: Vec<&str> = text.lines().collect();
            assert!(text.ends_with('\n'));
            assert_eq!(lines.len(), 10);
            assert_eq!(lines[0], "# agent · warmup 2 s · measure 10 s");
            assert!(lines[1].starts_with("machine: "));
            assert!(lines[1].contains(" · macOS "));
            assert!(lines[1].contains(" build · power: "));
            assert_eq!(lines[2], "");
            assert_eq!(
                lines[3..],
                [
                    "agent CPU: 30.0 ms/s (user 22.0 ms/s, system 8.0 ms/s)",
                    "threads: main 2.5 ms/s · render 18.0 ms/s · windows 5.0 ms/s · other 4.5 ms/s",
                    "cores: P 1.25 ms/s at 3.20 GHz · E 28.8 ms/s at 1.43 GHz · instructions 75.0 M/s, 2.500 M per frame · energy 45.0 mW",
                    "window polls: full 0.3/s · numbers only 10.0/s",
                    "WindowServer CPU: 42.0 ms/s",
                    "frames: 30.0/s · skipped (no free surface) 2 · GPU per frame mean 0.600 ms",
                    "commit intervals >= 1.5 frames: 2 of 300 (0.67%)",
                ]
            );
        }

        #[test]
        fn mac_report_handles_missing_cores_compositor_and_zero_frames() {
            let (mut a, mut b) = fixed_samples();
            a.cores = None;
            b.cores = None;
            a.compositor = None;
            b.compositor = None;
            b.frames = a.frames;
            b.gpu_frames = a.gpu_frames;
            b.gpu_ns = a.gpu_ns;
            b.intervals = a.intervals;
            b.late = a.late;
            let text = render(&a, &b, 1.5, 5.0);
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(lines[0], "# agent · warmup 1.5 s · measure 5 s");
            assert_eq!(lines[5], "cores: n/a");
            assert_eq!(lines[7], "WindowServer CPU: n/a");
            assert_eq!(
                lines[8],
                "frames: 0.0/s · skipped (no free surface) 2 · GPU per frame mean 0.000 ms"
            );
            assert_eq!(lines[9], "commit intervals >= 1.5 frames: 0 of 1 (0.00%)");
        }
    }
}

#[cfg(windows)]
mod win {
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::{Duration, Instant};

    use platform_win::stats::{
        CHECK_SURFACE, COUNTERS, CoreCounters as WinCoreCounters, EVENTS, SETUP, SURFACE_CHECK,
        core_counters, dwm_cpu, machine_summary, process_cpu, start_measurement, thread_cpu,
    };

    use super::report::{
        self, CoreCounters, ReportContext, Sample, aggregate_threads, build_kind, format_pauses,
        format_surface_check,
    };

    fn map_cores(c: WinCoreCounters) -> CoreCounters {
        CoreCounters {
            cpu_ns: c.cpu_ns,
            p_cpu_ns: c.p_cpu_ns,
            instructions: c.instructions,
            cycles: c.cycles,
            p_cycles: c.p_cycles,
            energy_nj: c.energy_nj,
        }
    }

    fn sample() -> Sample {
        let (user, system) = process_cpu();
        Sample {
            at: Instant::now(),
            user,
            system,
            cores: core_counters().map(map_cores),
            threads: aggregate_threads(thread_cpu()),
            compositor: dwm_cpu().map(|d| d.as_secs_f64()),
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

    pub fn spawn(warmup: f64, measure: f64, report_path: Option<String>) {
        start_measurement();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(warmup));
            let a = sample();
            std::thread::sleep(Duration::from_secs_f64(measure));
            let b = sample();
            let machine = machine_summary(build_kind());
            let setup = SETUP.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let mut text = report::render(
                &a,
                &b,
                &ReportContext {
                    warmup,
                    measure,
                    machine: &machine,
                    setup: &setup,
                    compositor_label: "DWM",
                },
            );
            text.push_str(&surface_check());
            text.push_str(&pauses());
            print!("{text}");
            if let Err(err) = super::write_report(report_path.as_deref(), &text) {
                eprintln!("{err}");
                std::process::exit(1);
            }
            std::process::exit(0);
        });
    }

    fn surface_check() -> String {
        *SURFACE_CHECK.lock().unwrap_or_else(|e| e.into_inner()) = None;
        CHECK_SURFACE.store(true, Relaxed);
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(50));
            if let Some(counts) = *SURFACE_CHECK.lock().unwrap_or_else(|e| e.into_inner()) {
                return format_surface_check(Some(counts));
            }
        }
        format_surface_check(None)
    }

    fn pauses() -> String {
        let log = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        format_pauses(
            COUNTERS.paused_ticks.load(Relaxed),
            COUNTERS.paused_frames.load(Relaxed),
            &log,
        )
    }
}

#[cfg(target_os = "macos")]
pub use mac::spawn;
#[cfg(windows)]
pub use win::spawn;

#[cfg(test)]
mod tests {
    use super::write_report;

    #[test]
    fn write_report_returns_a_single_line_error_for_an_unwritable_path() {
        assert_eq!(write_report(None, "report"), Ok(()));

        let dir = std::env::temp_dir().join(format!("mistle-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ok_path = dir.join("ok.txt");
        assert_eq!(write_report(ok_path.to_str(), "hello\n"), Ok(()));
        assert_eq!(std::fs::read_to_string(&ok_path).unwrap(), "hello\n");

        for bad in [dir.join("missing/report.txt"), dir.clone()] {
            let err = write_report(bad.to_str(), "hello\n").unwrap_err();
            assert!(!err.contains('\n'), "{err:?}");
            assert!(err.starts_with("write report "), "{err:?}");
        }

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
