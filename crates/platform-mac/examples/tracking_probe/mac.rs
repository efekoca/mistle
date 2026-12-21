//! Spike: live window bounds during user drags, and window-list changes on close/minimize/Space switch.
//!
//! Usage: tracking_probe <seconds> [report-path]
//! While it runs: drag a window slowly, fling one, resize one, minimize one, close one,
//! switch Spaces and back, hide an app with cmd-H, click a window behind another.
//! The report is rewritten after every line, so an early quit keeps what was logged.

#[path = "../common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::Instant;

use block2::RcBlock;
use common::*;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSEventType, NSScreen,
    NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidHideApplicationNotification,
    NSWorkspaceDidTerminateApplicationNotification, NSWorkspaceDidUnhideApplicationNotification,
};
use objc2_core_foundation::CGRect;
use objc2_core_graphics::CGWindowListOption;
use objc2_foundation::{NSNotification, NSTimer};

struct Sample {
    t: f64,
    cursor: (f64, f64),
    bounds: CGRect,
    query_us: f64,
}

struct Drag {
    id: u32,
    start: f64,
    offset: (f64, f64),
    dragged_events: u32,
    samples: Vec<Sample>,
}

struct State {
    t0: Instant,
    screen_height: f64,
    events: HashMap<&'static str, u32>,
    drag: Option<Drag>,
    visible: HashMap<u32, i32>,
    /// Layer-0 window ids, front to back.
    order: Vec<u32>,
    gone: HashSet<u32>,
    space_changes: Vec<f64>,
    report: Report,
    report_path: Option<String>,
}

fn layer0_windows() -> Vec<Win> {
    parse(&copy_list(VISIBLE, 0))
        .into_iter()
        .filter(|w| w.layer == 0)
        .collect()
}

fn front(ids: &[u32]) -> &[u32] {
    &ids[..ids.len().min(5)]
}

impl State {
    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    fn cursor(&self) -> (f64, f64) {
        let p = NSEvent::mouseLocation();
        (p.x, self.screen_height - p.y)
    }

    fn log(&mut self, s: String) {
        let line = format!("[{:6.2}s] {s}", self.now());
        self.report.line(line);
        self.report.save(self.report_path.clone());
    }

    /// Logs when windows present in both snapshots changed their relative order.
    fn check_order(&mut self, ids: Vec<u32>, cause: &str) {
        let before: Vec<u32> = self
            .order
            .iter()
            .copied()
            .filter(|id| ids.contains(id))
            .collect();
        let after: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|id| self.order.contains(id))
            .collect();
        if before != after {
            self.log(format!(
                "z-order changed ({cause}) · front: {:?}",
                front(&ids)
            ));
        }
        self.order = ids;
    }

    fn mouse_down(&mut self) {
        let (x, y) = self.cursor();
        let windows = layer0_windows();
        let hit = windows.iter().find(|w| {
            let b = w.bounds;
            x >= b.origin.x
                && x <= b.origin.x + b.size.width
                && y >= b.origin.y
                && y <= b.origin.y + b.size.height
        });
        let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
        self.log(format!(
            "mouse down at ({x:.0}, {y:.0}) pt · hit window: {} · front: {:?}",
            hit.map_or("none".to_owned(), |w| w.id.to_string()),
            front(&ids)
        ));
        self.drag = hit.map(|w| Drag {
            id: w.id,
            start: self.now(),
            offset: (x - w.bounds.origin.x, y - w.bounds.origin.y),
            dragged_events: 0,
            samples: Vec::new(),
        });
        self.check_order(ids, "mouse down");
    }

    fn sample_drag(&mut self) {
        let cursor = self.cursor();
        let t = self.now();
        let Some(drag) = &mut self.drag else { return };
        let started = Instant::now();
        let Some(win) = parse(&describe(&[drag.id])).into_iter().next() else {
            return;
        };
        let query_us = started.elapsed().as_secs_f64() * 1e6;
        drag.samples.push(Sample {
            t,
            cursor,
            bounds: win.bounds,
            query_us,
        });
    }

    fn mouse_up(&mut self) {
        self.report_drag();
        let ids = layer0_windows().iter().map(|w| w.id).collect();
        self.check_order(ids, "mouse up");
    }

    fn report_drag(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        let s = &drag.samples;
        let (Some(first), Some(last)) = (s.first(), s.last()) else {
            return self.log(format!(
                "drag window {} · no samples (released within one tick)",
                drag.id
            ));
        };
        let moved = |a: &Sample, b: &Sample| a.cursor != b.cursor;
        let mut changes = Vec::new();
        let mut stale_max: f64 = 0.0;
        let mut last_change = first.t;
        for w in s.windows(2) {
            if w[1].bounds != w[0].bounds {
                changes.push((w[1].t - last_change) * 1e3);
                last_change = w[1].t;
            } else if moved(&w[0], &w[1]) {
                stale_max = stale_max.max((w[1].t - last_change) * 1e3);
            }
        }
        let mut deviation: Vec<f64> = s
            .iter()
            .map(|p| {
                let dx = p.cursor.0 - p.bounds.origin.x - drag.offset.0;
                let dy = p.cursor.1 - p.bounds.origin.y - drag.offset.1;
                dx.hypot(dy)
            })
            .collect();
        let mut query: Vec<f64> = s.iter().map(|p| p.query_us).collect();
        let resized = first.bounds.size != last.bounds.size;
        let travel = (last.cursor.0 - first.cursor.0).hypot(last.cursor.1 - first.cursor.1);
        let step =
            |a: &Sample, b: &Sample| (b.cursor.0 - a.cursor.0).hypot(b.cursor.1 - a.cursor.1);
        let path: f64 = s.windows(2).map(|w| step(&w[0], &w[1])).sum();
        let mut speed: Vec<f64> = s
            .windows(2)
            .filter(|w| w[1].t > w[0].t)
            .map(|w| step(&w[0], &w[1]) / (w[1].t - w[0].t))
            .chain([0.0])
            .collect();
        let (d, q, v) = (stats(&mut deviation), stats(&mut query), stats(&mut speed));
        if let Some(report) = &self.report_path {
            let rows: Vec<String> = s
                .iter()
                .map(|p| {
                    let b = p.bounds;
                    format!(
                        "{:.4},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1}",
                        p.t,
                        p.cursor.0,
                        p.cursor.1,
                        b.origin.x,
                        b.origin.y,
                        b.size.width,
                        b.size.height
                    )
                })
                .collect();
            let file = format!(
                "{}-drag-{:.0}s.csv",
                report.trim_end_matches(".txt"),
                drag.start
            );
            std::fs::write(
                file,
                format!("t,cursor_x,cursor_y,x,y,w,h\n{}\n", rows.join("\n")),
            )
            .expect("write drag csv");
        }
        let updates = if changes.is_empty() {
            "no bounds change during drag".to_owned()
        } else {
            let c = stats(&mut changes);
            format!(
                "{} bounds changes, interval p50 {:.1} ms p95 {:.1} ms max {:.1} ms",
                changes.len(),
                c.p50,
                c.p95,
                c.max
            )
        };
        self.log(format!(
            "drag window {} · {:.2} s · {} samples · {} dragged events · cursor path {path:.0} pt (net {travel:.0}) · speed p50 {:.0} p95 {:.0} pt/s · resized: {resized}",
            drag.id,
            last.t - drag.start,
            s.len(),
            drag.dragged_events,
            v.p50,
            v.p95
        ));
        self.log(format!(
            "  {updates} · max staleness while cursor moved {stale_max:.1} ms · cursor-window deviation p50 {:.1} pt p95 {:.1} pt max {:.1} pt · query wall p50 {:.0} µs p95 {:.0} µs",
            d.p50, d.p95, d.max, q.p50, q.p95
        ));
    }

    fn poll_lists(&mut self) {
        let windows = layer0_windows();
        let now: HashMap<u32, i32> = windows.iter().map(|w| (w.id, w.pid)).collect();
        let all: HashSet<u32> = parse(&copy_list(CGWindowListOption::OptionAll, 0))
            .iter()
            .map(|w| w.id)
            .collect();
        let t = self.now();
        let space_near = |times: &[f64]| times.iter().any(|&s| (s - t).abs() < 1.0);
        let left: Vec<(u32, i32)> = self
            .visible
            .iter()
            .filter(|(id, _)| !now.contains_key(id))
            .map(|(&id, &pid)| (id, pid))
            .collect();
        for (id, pid) in left {
            let near = space_near(&self.space_changes);
            self.log(format!(
                "window {id} (pid {pid}) left visible list · still in all-windows list: {} · Space change within 1 s: {near}",
                all.contains(&id)
            ));
            self.gone.insert(id);
        }
        let back: Vec<u32> = now
            .keys()
            .filter(|id| self.gone.contains(id))
            .copied()
            .collect();
        for id in back {
            self.gone.remove(&id);
            self.log(format!("window {id} is visible again"));
        }
        self.visible = now;
        self.check_order(windows.iter().map(|w| w.id).collect(), "poll");
    }
}

pub(super) fn run() {
    let args: Vec<String> = std::env::args().collect();
    let seconds: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(90.0);
    let report_path = args.get(2).cloned();

    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let mut report = Report::new();
    report.line(format!("# tracking probe · {seconds} s"));
    report.line(header());
    report.line(permissions());
    let state = Rc::new(RefCell::new(State {
        t0: Instant::now(),
        screen_height: NSScreen::screens(mtm).objectAtIndex(0).frame().size.height,
        events: HashMap::new(),
        drag: None,
        visible: HashMap::new(),
        order: Vec::new(),
        gone: HashSet::new(),
        space_changes: Vec::new(),
        report,
        report_path: report_path.clone(),
    }));
    state.borrow_mut().poll_lists();

    let on_event = {
        let state = state.clone();
        RcBlock::new(move |event: NonNull<NSEvent>| {
            let mut s = state.borrow_mut();
            let kind = unsafe { event.as_ref() }.r#type();
            let name = match kind {
                NSEventType::LeftMouseDown => "down",
                NSEventType::LeftMouseDragged => "dragged",
                _ => "up",
            };
            *s.events.entry(name).or_default() += 1;
            match kind {
                NSEventType::LeftMouseDown => s.mouse_down(),
                NSEventType::LeftMouseDragged => {
                    if let Some(d) = &mut s.drag {
                        d.dragged_events += 1;
                    }
                }
                _ => s.mouse_up(),
            }
        })
    };
    let _monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
        NSEventMask::LeftMouseDown | NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp,
        &on_event,
    );
    state.borrow_mut().log(format!(
        "global mouse monitor installed: {}",
        _monitor.is_some()
    ));

    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    let names = unsafe {
        [
            ("space changed", NSWorkspaceActiveSpaceDidChangeNotification),
            ("app hidden", NSWorkspaceDidHideApplicationNotification),
            ("app unhidden", NSWorkspaceDidUnhideApplicationNotification),
            (
                "app activated",
                NSWorkspaceDidActivateApplicationNotification,
            ),
            (
                "app terminated",
                NSWorkspaceDidTerminateApplicationNotification,
            ),
        ]
    };
    let observers: Vec<_> = names
        .into_iter()
        .map(|(label, name)| {
            let state = state.clone();
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                let mut s = state.borrow_mut();
                if label == "space changed" {
                    let t = s.now();
                    s.space_changes.push(t);
                }
                s.log(format!("notification: {label}"));
            });
            unsafe {
                center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
            }
        })
        .collect();

    let tick = {
        let state = state.clone();
        RcBlock::new(move |_: NonNull<NSTimer>| state.borrow_mut().sample_drag())
    };
    let poll = {
        let state = state.clone();
        RcBlock::new(move |_: NonNull<NSTimer>| state.borrow_mut().poll_lists())
    };
    let finish = RcBlock::new(move |_: NonNull<NSTimer>| {
        let mut s = state.borrow_mut();
        let events = format!("{:?}", s.events);
        s.log(format!("global monitor event counts: {events}"));
        s.report.save(report_path.clone());
        std::process::exit(0);
    });
    unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0 / 120.0, true, &tick);
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.25, true, &poll);
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, false, &finish);
    }
    let _keep = observers;
    app.run();
}
