//! Spike: cost of CGWindowList queries (caller CPU and WindowServer CPU).
//!
//! Usage: cargo run --release -p platform-mac --example window_list_bench -- <report-path>

#[path = "../common/mod.rs"]
mod common;

use std::hint::black_box;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::*;
use objc2_core_graphics::{CGWindowListCreate, CGWindowListOption};

const ITERATIONS: usize = 400;
const GAP: Duration = Duration::from_millis(5);
const WS_PHASE: Duration = Duration::from_secs(15);

type Case<'a> = (&'static str, Box<dyn Fn() + 'a>);

pub(super) fn run() {
    let mut r = Report::new();
    r.line("# window list bench");
    r.line(header());
    r.line(permissions());

    let t = Instant::now();
    let cpu = thread_cpu_ns();
    while t.elapsed() < Duration::from_millis(20) {
        std::hint::spin_loop();
    }
    r.line(format!(
        "clock sanity: busy loop wall {:.2} ms, thread cpu {:.2} ms",
        t.elapsed().as_secs_f64() * 1e3,
        (thread_cpu_ns() - cpu) as f64 / 1e6
    ));

    let visible = parse(&copy_list(VISIBLE, 0));
    let all = parse(&copy_list(CGWindowListOption::OptionAll, 0));
    let normal: Vec<u32> = visible
        .iter()
        .filter(|w| w.layer == 0)
        .map(|w| w.id)
        .collect();
    let front = *normal.first().expect("no layer-0 window on screen");
    let subset: Vec<u32> = normal.iter().take(10).copied().collect();
    r.line(format!(
        "windows: visible={} (layer 0: {}), all={}, subset={}",
        visible.len(),
        normal.len(),
        all.len(),
        subset.len()
    ));
    r.line(format!(
        "returned: describe(1)={} describe(subset)={} including(1)={}",
        parse(&describe(&[front])).len(),
        parse(&describe(&subset)).len(),
        parse(&copy_list(CGWindowListOption::OptionIncludingWindow, front)).len()
    ));

    let cases: [Case; 7] = [
        (
            "visible list, call only",
            Box::new(|| drop(black_box(copy_list(VISIBLE, 0)))),
        ),
        (
            "visible list, call + parse",
            Box::new(|| drop(black_box(parse(&copy_list(VISIBLE, 0))))),
        ),
        (
            "all windows list, call only",
            Box::new(|| drop(black_box(copy_list(CGWindowListOption::OptionAll, 0)))),
        ),
        (
            "visible ids only (CGWindowListCreate)",
            Box::new(|| drop(black_box(CGWindowListCreate(VISIBLE, 0)))),
        ),
        (
            "describe 1 window, call + parse",
            Box::new(|| drop(black_box(parse(&describe(&[front]))))),
        ),
        (
            "describe subset, call + parse",
            Box::new(|| drop(black_box(parse(&describe(&subset))))),
        ),
        (
            "IncludingWindow 1 window, call + parse",
            Box::new(|| {
                drop(black_box(parse(&copy_list(
                    CGWindowListOption::OptionIncludingWindow,
                    front,
                ))))
            }),
        ),
    ];

    r.line("");
    r.line("| case | cpu p50 µs | cpu p95 µs | cpu mean µs | wall p50 µs | wall p95 µs | ms/s @5 Hz | @10 Hz | @60 Hz |");
    r.line("|---|---|---|---|---|---|---|---|---|");
    for (name, f) in &cases {
        for _ in 0..20 {
            f();
        }
        let (mut cpu, mut wall) = (
            Vec::with_capacity(ITERATIONS),
            Vec::with_capacity(ITERATIONS),
        );
        for _ in 0..ITERATIONS {
            let (c, t) = (thread_cpu_ns(), Instant::now());
            f();
            wall.push(t.elapsed().as_secs_f64() * 1e6);
            cpu.push((thread_cpu_ns() - c) as f64 / 1e3);
            sleep(GAP);
        }
        let (c, w) = (stats(&mut cpu), stats(&mut wall));
        let per_sec = |hz: f64| c.mean * hz / 1e3;
        r.line(format!(
            "| {name} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} | {:.2} | {:.2} | {:.2} |",
            c.p50,
            c.p95,
            c.mean,
            w.p50,
            w.p95,
            per_sec(5.0),
            per_sec(10.0),
            per_sec(60.0)
        ));
    }

    let Some(ws) = window_server_pid() else {
        r.line("WindowServer pid not found");
        return r.save(std::env::args().nth(1));
    };
    r.line("");
    r.line(format!(
        "WindowServer CPU (ps, {} s phases, idle vs visible list + parse at 60 Hz):",
        WS_PHASE.as_secs()
    ));
    for round in 1..=3 {
        for polling in [false, true] {
            let (before, t) = (process_cpu_secs(&ws), Instant::now());
            while t.elapsed() < WS_PHASE {
                if polling {
                    black_box(parse(&copy_list(VISIBLE, 0)));
                }
                sleep(Duration::from_micros(16_667));
            }
            let delta = process_cpu_secs(&ws).zip(before).map(|(a, b)| a - b);
            r.line(format!(
                "  round {round} {:>7}: {}",
                if polling { "polling" } else { "idle" },
                delta.map_or("n/a".into(), |d| format!(
                    "{:.1} ms/s",
                    d * 1e3 / t.elapsed().as_secs_f64()
                ))
            ));
        }
    }
    r.save(std::env::args().nth(1));
}
