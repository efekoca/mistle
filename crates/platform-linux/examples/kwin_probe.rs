//! Prints what KWin reports about windows and how late it arrives, then a summary as JSON.
//!
//! `kwin_probe <seconds> [summary.json]`

#[cfg(target_os = "linux")]
fn main() {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use platform_linux::kwin::{Event, Feed, Windows};

    let args: Vec<String> = std::env::args().collect();
    let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let (sender, events) = mpsc::channel();
    let _feed = Feed::start(move |event| {
        // KWin dates its reports in milliseconds since the epoch.
        let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let _ = sender.send((at.as_secs_f64() * 1000.0, event));
    })
    .unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    println!("loaded the window script");
    let mut windows = Windows::new(std::process::id());
    let start = Instant::now();
    let (mut lists, mut moves, mut unknown, mut dragged) = (0u32, 0u32, 0u32, 0u32);
    let mut late = Vec::new();
    loop {
        let left = secs - start.elapsed().as_secs_f64();
        if left <= 0.0 {
            break;
        }
        match events.recv_timeout(Duration::from_secs_f64(left)) {
            Ok((at, Event::Windows(report))) => {
                lists += 1;
                late.push(at - report.t);
                let screens = report.screens.len();
                let full = report.windows.iter().filter(|w| w.fullscreen).count();
                let now = start.elapsed().as_secs_f64();
                windows.report(report, now);
                let s = windows.snapshot(now);
                println!(
                    "list at {:.1}s: {screens} screens, {} windows, {} held, {} minimised, {full} full screen, active {:?}",
                    start.elapsed().as_secs_f64(),
                    s.windows.len(),
                    s.held.len(),
                    s.minimised.len(),
                    windows.active()
                );
                for w in &s.windows {
                    let f = w.frame;
                    println!("  {} {} {} {} {}", w.id, f.x, f.y, f.width, f.height);
                }
            }
            Ok((_, Event::Here(_) | Event::Escaped | Event::Chosen(..))) => {}
            Ok((at, Event::Moved(w))) => {
                moves += 1;
                late.push(at - w.t);
                println!(
                    "move at {:.3}s: {} {} {} {} {} moving={}",
                    start.elapsed().as_secs_f64(),
                    w.id,
                    w.x,
                    w.y,
                    w.w,
                    w.h,
                    w.moving
                );
                if w.moving {
                    dragged += 1;
                }
                if !windows.moved(w, start.elapsed().as_secs_f64()) {
                    unknown += 1;
                }
            }
            Ok((_, Event::ShowingDesktop(on))) => {
                println!("showing the desktop: {on}");
                windows.showing_desktop = on;
            }
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => {
                eprintln!("the feed stopped");
                break;
            }
        }
    }
    late.sort_by(f64::total_cmp);
    let at = |q: f64| {
        late.get(((late.len() as f64 - 1.0) * q).round() as usize)
            .copied()
    };
    let summary = serde_json::json!({
        "seconds": secs,
        "lists": lists,
        "moves": moves,
        "moves_while_dragged": dragged,
        "moves_before_any_list": unknown,
        "late_ms": { "p50": at(0.5), "p95": at(0.95), "max": late.last() },
        "windows": windows.snapshot(0.0).windows.len(),
    });
    println!("{summary}");
    if let Some(path) = args.get(2) {
        std::fs::write(path, summary.to_string()).expect("write the summary");
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("kwin_probe runs on Linux.");
}
