//! Recognises a full-screen app that has almost finished sliding off its screen. macOS announces
//! the Space behind it only a third of a second later.
use std::ops::Range;
use std::time::{Duration, Instant};

use super::{Area, Listed, spans};

/// Slack when matching a window to its screen, in points.
const SLACK: f64 = 4.0;
/// How much of the window may still be on the screen.
const MARGIN: f64 = 30.0;
/// Farthest past the edge the window comes to rest. The next Space's window lies beyond.
const GAP: f64 = 200.0;
/// Fastest the slide may still be, in points per second. Windows any faster shake their snow off.
const SETTLING: f64 = 200.0;
/// Polls closer together can't tell the speed; ones farther apart missed the slide.
const APART: Range<Duration> = Duration::from_millis(20)..Duration::from_millis(200);

#[derive(Clone, Copy)]
struct Seen {
    id: u32,
    dx: f64,
    at: Instant,
}

/// Where the window sliding off each screen was in the previous poll.
#[derive(Default)]
pub(super) struct Slides(Vec<Option<Seen>>);

impl Slides {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn leaving(&mut self, areas: &[Area], i: usize, list: &[Listed], now: Instant) -> bool {
        self.0.resize(areas.len(), None);
        let seen = sliding_off(areas, i, list).map(|(id, dx)| Seen { id, dx, at: now });
        let last = std::mem::replace(&mut self.0[i], seen);
        let Some((seen, last)) = seen.zip(last).filter(|(seen, last)| seen.id == last.id) else {
            return false;
        };
        let dt = now.saturating_duration_since(last.at);
        if dt < APART.start {
            self.0[i] = Some(last);
            return false;
        }
        let out = (seen.dx - last.dx) * seen.dx.signum();
        APART.contains(&dt) && (-1.0..=SETTLING * dt.as_secs_f64()).contains(&out)
    }
}

/// The only full-screen window around `areas[i]`, once it is off the screen: its id and offset.
fn sliding_off(areas: &[Area], i: usize, list: &[Listed]) -> Option<(u32, f64)> {
    let screen = areas[i].frame;
    let mut windows = list.iter().filter_map(|w| {
        let r = w.window.frame;
        let dx = r.x - screen.x;
        let elsewhere = || {
            let mut others = areas.iter().enumerate().filter(|(j, _)| *j != i);
            others.any(|(_, a)| spans(a, r, a.menu_bar))
        };
        (w.app_window() && fills(&areas[i], w) && dx.abs() <= screen.width + GAP && !elsewhere())
            .then_some((w.window.id, dx))
    });
    let only = windows.next().filter(|_| windows.next().is_none());
    only.filter(|(_, dx)| dx.abs() >= screen.width - MARGIN)
}

/// Whether the window has the size and height of a full-screen one on this screen.
fn fills(area: &Area, w: &Listed) -> bool {
    let (s, r) = (area.frame, w.window.frame);
    (r.width - s.width).abs() <= SLACK
        && [0.0, area.menu_bar].iter().any(|top| {
            (r.y - s.y - top).abs() <= SLACK && (r.height - s.height + top).abs() <= SLACK
        })
}

#[cfg(test)]
mod tests {
    use effects_core::{Rect, Window};

    use super::*;

    const AREA: Area = Area {
        frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
        menu_bar: 33.0,
    };

    fn window(id: u32, frame: Rect) -> Listed {
        Listed {
            window: Window {
                id,
                frame,
                seen: 0.0,
            },
            layer: 0,
            pid: 1,
            visible: true,
            panel: false,
            aside: false,
        }
    }

    fn full_screen(id: u32, x: f64) -> Listed {
        window(id, Rect::new(x, 33.0, 1512.0, 949.0))
    }

    /// Whether each poll, given by its time in ms, says the screen's window is leaving.
    fn leaving(areas: &[Area], polls: &[(u64, &[Listed])]) -> Vec<bool> {
        let start = Instant::now();
        let mut slides = Slides::default();
        polls
            .iter()
            .map(|(ms, list)| slides.leaving(areas, 0, list, start + Duration::from_millis(*ms)))
            .collect()
    }

    #[test]
    fn a_measured_swipe_counts_as_leaving_once_it_settles() {
        for side in [1.0, -1.0] {
            let path = [
                (320, 1458.0),
                (360, 1492.0),
                (400, 1516.0),
                (440, 1533.0),
                (480, 1545.0),
                (520, 1554.0),
                (560, 1560.0),
                (600, 1565.0),
                (640, 1568.0),
            ];
            // The strip above the app and a desktop window sliding in are no full-screen apps.
            let lists = path.map(|(ms, x)| {
                let strip = window(11, Rect::new(side * x, 0.0, 1512.0, 32.0));
                let desktop = window(20, Rect::new(side * (x - 1576.0), 34.0, 1512.0, 882.0));
                (ms, [full_screen(10, side * x), strip, desktop])
            });
            let polls = lists.each_ref().map(|(ms, list)| (*ms, &list[..]));
            let settled = path.map(|(ms, _)| ms >= 560);
            assert_eq!(leaving(&[AREA], &polls), settled);
        }
    }

    #[test]
    fn anything_but_one_window_coming_to_rest_off_the_screen_is_not_leaving() {
        let two = |a: Listed, b: Listed| leaving(&[AREA], &[(0, &[a]), (40, &[b])])[1];
        assert!(two(full_screen(10, 1560.0), full_screen(10, 1562.0)));
        assert!(!two(full_screen(10, 900.0), full_screen(10, 900.0)), "held");
        assert!(
            !two(full_screen(10, 1565.0), full_screen(10, 1560.0)),
            "pulled back"
        );
        assert!(
            !two(full_screen(10, 1560.0), full_screen(12, 1560.0)),
            "another app"
        );
        let maximised = || window(20, Rect::new(0.0, 34.0, 1512.0, 882.0));
        assert!(!two(maximised(), maximised()));
        assert!(!leaving(&[AREA], &[(0, &[]), (40, &[])])[1]);

        // One full-screen app makes way for another.
        let swap = |x: f64| [full_screen(10, 1500.0 + x), full_screen(12, -76.0 + x)];
        assert!(!leaving(&[AREA], &[(0, &swap(60.0)), (40, &swap(62.0))])[1]);

        // A wake-up in between can't make a fast swipe look slow, nor a late poll a long one.
        let at = |x| [full_screen(10, x)];
        let early: &[(u64, &[Listed])] = &[(0, &at(1490.0)), (5, &at(1493.0)), (40, &at(1520.0))];
        assert_eq!(leaving(&[AREA], early), [false; 3]);
        assert!(!leaving(&[AREA], &[(0, &at(1560.0)), (500, &at(1562.0))])[1]);
    }

    #[test]
    fn a_full_screen_app_on_the_next_display_neither_leaves_nor_hides_one_that_does() {
        let right = Area {
            frame: Rect::new(1512.0, 0.0, 1512.0, 982.0),
            menu_bar: 33.0,
        };
        let areas = [AREA, right];
        let other = || full_screen(30, 1512.0);
        assert!(!leaving(&areas, &[(0, &[other()]), (40, &[other()])])[1]);
        let list = |x| [full_screen(10, x), other()];
        assert!(leaving(&areas, &[(0, &list(1558.0)), (40, &list(1560.0))])[1]);
    }
}
