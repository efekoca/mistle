//! Window frames from the desktop. A script loaded into KWin at run time, or the extension in
//! GNOME, reports every window over D-Bus: a full list when windows come, go or restack, and one
//! window as it moves.

use std::borrow::Cow;
use std::collections::VecDeque;

use effects_core::screens::{Snapshot, TRAIL};
use effects_core::{Rect, Window};
use serde::Deserialize;

#[cfg(target_os = "linux")]
mod bus;
#[cfg(target_os = "linux")]
pub use bus::{Error, Event, Feed, Mover};

/// JavaScript that runs inside KWin.
pub struct Script {
    /// What KWin keeps it under, so a later run can unload one a crash left behind.
    pub name: &'static str,
    pub source: Cow<'static, str>,
}

pub const WINDOWS: Script = Script {
    name: "mistle-windows",
    source: Cow::Borrowed(include_str!("kwin/windows.js")),
};
pub const POINTER: Script = Script {
    name: "mistle-pointer",
    source: Cow::Borrowed(include_str!("kwin/pointer.js")),
};

/// Minimises `windows`, which come back to front, or brings them back. Then `front`, if it is
/// there, gets the keyboard. It runs once.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn stowing(windows: &[String], away: bool, front: Option<&str>) -> Script {
    let source = format!(
        r#"const all = workspace.windowList();
const find = id => all.find(w => String(w.internalId) === id);
for (const id of {windows}) {{
    const w = find(id);
    if (w) w.minimized = {away};
}}
const front = find({front});
if (front) workspace.activeWindow = front;
"#,
        windows = serde_json::json!(windows),
        front = serde_json::json!(front),
    );
    Script {
        name: "mistle-stow",
        source: source.into(),
    }
}

/// The numbers of KWin's scripts, from what it tells about `/Scripting`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn numbers(introspected: &str) -> Vec<i32> {
    let nodes = introspected.split("<node name=\"Script").skip(1);
    nodes
        .filter_map(|node| node.split('"').next()?.parse().ok())
        .collect()
}

pub const SERVICE: &str = "app.getmistle.mistle";
pub const PATH: &str = "/app/getmistle/mistle/Windows";
pub const INTERFACE: &str = "app.getmistle.mistle.Windows";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    App,
    /// Kept above the others: hides what is behind it but catches no snow.
    Above,
    Dock,
    Desktop,
    Other,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Reported {
    pub id: String,
    pub pid: u32,
    pub kind: Kind,
    /// What KWin calls its app.
    #[serde(default)]
    pub class: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub fullscreen: bool,
    pub minimized: bool,
    /// Tucked away by KWin, like a panel that hides itself.
    #[serde(default)]
    pub hidden: bool,
    /// How far above the edge a dock floats, where the desktop says so. Then its frame goes from
    /// its top down to the edge.
    #[serde(default)]
    pub gap: Option<f64>,
    /// On the current virtual desktop and activity.
    pub here: bool,
    /// Has the keyboard.
    #[serde(default)]
    pub active: bool,
    pub moving: bool,
    /// When KWin sent it, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub t: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Screen {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// What a maximised window fills, as x, y, width and height: the rest belongs to panels.
    #[serde(default)]
    pub area: Option<[f64; 4]>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Report {
    #[serde(default)]
    pub activity: String,
    pub screens: Vec<Screen>,
    /// Back to front.
    pub windows: Vec<Reported>,
    pub t: f64,
}

/// A window that moved this recently, in seconds, is where it was then; one that has stood still
/// longer is there now. Moves come at the compositor's 60 Hz or faster.
const SETTLED: f64 = 0.025;
struct Known {
    id: u32,
    window: Reported,
    /// When it was first seen where it is.
    since: f64,
}

/// A panel from its top down to the edge of the screen, and how far above the edge it floats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub rect: Rect,
    pub gap: f64,
}

/// KWin's latest word on every window, with the small ids the shared crates use. Times are the
/// caller's monotonic seconds.
pub struct Windows {
    own_pid: u32,
    next_id: u32,
    /// The current one's id: Plasma keeps other desktops for each.
    pub activity: String,
    screens: Vec<Screen>,
    /// Connectors with the keys of the screens on them.
    keys: Vec<(String, String)>,
    /// Back to front.
    known: Vec<Known>,
    trail: VecDeque<Window>,
    /// KWin hides them all to show the desktop.
    pub showing_desktop: bool,
}

impl Reported {
    fn frame(&self) -> Rect {
        Rect::new(self.x, self.y, self.w, self.h)
    }
}

impl Windows {
    pub fn new(own_pid: u32) -> Self {
        Self {
            own_pid,
            next_id: 1,
            activity: String::new(),
            screens: Vec::new(),
            keys: Vec::new(),
            known: Vec::new(),
            trail: VecDeque::new(),
            showing_desktop: false,
        }
    }

    fn shown(&self, window: &Reported) -> bool {
        let desktop = matches!(window.kind, Kind::Dock | Kind::Desktop);
        window.here && !window.minimized && !window.hidden && (desktop || !self.showing_desktop)
    }

    /// Whether `report` has another activity or other screens than the last one: then other
    /// desktops show, or the same ones elsewhere.
    pub fn shows_elsewhere(&self, report: &Report) -> bool {
        let at = |s: &Screen| (s.name.clone(), [s.x, s.y, s.w, s.h]);
        report.activity != self.activity
            || !report
                .screens
                .iter()
                .map(at)
                .eq(self.screens.iter().map(at))
    }

    pub fn report(&mut self, report: Report, now: f64) {
        self.activity = report.activity;
        self.screens = report.screens;
        let mut old = std::mem::take(&mut self.known);
        for window in report.windows {
            if window.pid == self.own_pid {
                continue;
            }
            let was = old
                .iter()
                .position(|k| k.window.id == window.id)
                .map(|i| old.swap_remove(i));
            let (id, since) = match was {
                Some(k) if k.window.frame() == window.frame() => (k.id, k.since),
                Some(k) => (k.id, now),
                None => {
                    self.next_id += 1;
                    (self.next_id - 1, now)
                }
            };
            self.known.push(Known { id, window, since });
        }
    }

    /// Takes one window's new frame; false when no list has named it yet.
    pub fn moved(&mut self, window: Reported, now: f64) -> bool {
        let Some(known) = self.known.iter_mut().find(|k| k.window.id == window.id) else {
            return false;
        };
        if known.window.frame() != window.frame() {
            known.since = now;
        }
        if self.trail.len() == TRAIL {
            self.trail.pop_front();
        }
        self.trail.push_back(Window {
            id: known.id,
            frame: window.frame(),
            seen: now,
        });
        known.window = window;
        true
    }

    /// The window with the keyboard.
    pub fn active(&self) -> Option<u32> {
        self.known.iter().find(|k| k.window.active).map(|k| k.id)
    }

    fn front(&self) -> Option<&Reported> {
        let front = self.known.iter().find(|k| k.window.active)?;
        matches!(front.window.kind, Kind::App | Kind::Above).then_some(&front.window)
    }

    /// The process and the class of the app in front.
    pub fn in_front(&self) -> Option<(u32, &str)> {
        self.front().map(|front| (front.pid, &*front.class))
    }

    /// What KWin calls the app window in front.
    pub fn front_id(&self) -> Option<&str> {
        self.front().map(|front| &*front.id)
    }

    /// What KWin calls the app windows on show, back to front.
    pub fn on_show(&self) -> Vec<String> {
        let shown = self.known.iter().map(|k| &k.window);
        let shown = shown.filter(|w| matches!(w.kind, Kind::App | Kind::Above) && self.shown(w));
        shown.map(|w| w.id.clone()).collect()
    }

    pub fn set_keys(&mut self, keys: Vec<(String, String)>) {
        self.keys = keys;
    }

    /// Where KWin has the screen with this key, which is its connector's name if it has no other.
    pub fn screen(&self, key: &str) -> Option<Rect> {
        let named = self.keys.iter().find(|(_, k)| k == key);
        let name = named.map_or(key, |(name, _)| name);
        let s = self.screens.iter().find(|s| s.name == name)?;
        Some(Rect::new(s.x, s.y, s.w, s.h))
    }

    /// The key of the screen whose upper left corner is at `x`, `y`.
    pub fn screen_at(&self, x: f64, y: f64) -> Option<&str> {
        let near = |a: f64, b: f64| (a - b).abs() < 1.0;
        let mut screens = self.screens.iter();
        let screen = screens.find(|s| near(s.x, x) && near(s.y, y))?;
        let named = self.keys.iter().find(|(name, _)| *name == screen.name);
        Some(named.map_or(&screen.name, |(_, key)| key))
    }

    /// Whether a full-screen window fills `screen`.
    pub fn full_screen(&self, screen: &Rect) -> bool {
        self.known.iter().any(|k| {
            let f = k.window.frame();
            k.window.fullscreen
                && self.shown(&k.window)
                && f.x <= screen.x
                && f.y <= screen.y
                && f.x + f.width >= screen.x + screen.width
                && f.y + f.height >= screen.y + screen.height
        })
    }

    /// Whether one app window hides all of the desktop on `screen` that the panels leave free.
    pub fn hides_desktop(&self, screen: &Rect) -> bool {
        let free = self.free(screen);
        self.known.iter().any(|k| {
            let f = k.window.frame().relative_to(screen);
            k.window.kind == Kind::App
                && self.shown(&k.window)
                && f.x <= free.x
                && f.y <= free.y
                && f.x + f.width >= free.x + free.width
                && f.y + f.height >= free.y + free.height
        })
    }

    /// The part of `screen` without the panels at its top and sides, in its own coordinates. A
    /// panel at the bottom doesn't count: beside it there is room.
    pub fn open(&self, screen: &Rect) -> Rect {
        let free = self.free(screen);
        Rect::new(free.x, free.y, free.width, screen.height - free.y)
    }

    /// What a maximised window fills of `screen`, in its coordinates.
    fn free(&self, screen: &Rect) -> Rect {
        let at = |s: &&Screen| (s.x, s.y) == (screen.x, screen.y);
        let area = self.screens.iter().find(at).and_then(|s| s.area);
        let [x, y, w, h] = area.unwrap_or([screen.x, screen.y, screen.width, screen.height]);
        Rect::new(x, y, w, h).relative_to(screen)
    }

    /// The panel along the bottom of `screen`, in the screen's coordinates.
    ///
    /// Plasma's panel floats inside its window, by the same margin on every side, until an app
    /// window comes near; then it fills the width and stands on the edge. Its window is the same
    /// either way, but the height it reserves is the panel's own.
    pub fn panel(&self, screen: &Rect) -> Option<Bar> {
        let free = self.free(screen);
        let reserved = screen.height - free.y - free.height;
        let shown = |kind| {
            self.known
                .iter()
                .filter(move |k| k.window.kind == kind && self.shown(&k.window))
                .map(|k| (k.window.frame().relative_to(screen), k.window.gap))
        };
        let (frame, gap) = shown(Kind::Dock).find(|(f, _)| {
            f.width > f.height
                && f.x < screen.width
                && f.x + f.width > 0.0
                && f.y < screen.height
                && (screen.height - f.y - f.height).abs() < 1.0
        })?;
        // A panel that hides itself reserves nothing, so nothing tells how high it stands.
        if reserved <= 0.0 {
            return None;
        }
        if let Some(gap) = gap {
            return Some(Bar { rect: frame, gap });
        }
        let margin = ((frame.height - reserved) / 2.0).max(0.0);
        let near = shown(Kind::App).any(|(w, _)| w.intersects(&frame));
        let (gap, height) = if near {
            (0.0, reserved)
        } else {
            (margin, frame.height - margin)
        };
        let rect = Rect::new(
            frame.x + gap,
            screen.height - height,
            frame.width - 2.0 * gap,
            height,
        );
        Some(Bar { rect, gap })
    }

    /// App windows front to back. Windows elsewhere are held so their snow waits.
    pub fn snapshot(&self, now: f64) -> Snapshot {
        let mut snapshot = Snapshot {
            trail: self.trail.clone(),
            ..Snapshot::default()
        };
        for Known { id, window, since } in self.known.iter().rev() {
            if !matches!(window.kind, Kind::App | Kind::Above) {
                continue;
            }
            if window.minimized {
                snapshot.minimised.push(*id);
            } else if !self.shown(window) {
                snapshot.held.push(*id);
            } else {
                snapshot.windows.push(Window {
                    id: *id,
                    frame: window.frame(),
                    seen: if now - since < SETTLED { *since } else { now },
                });
                if window.kind == Kind::Above {
                    snapshot.panels.push(*id);
                }
            }
        }
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One list as the script sends it.
    const LIST: &str = r#"{"screens":[{"name":"Virtual-1","x":0,"y":0,"w":1600,"h":1000,"area":[0,0,1600,956]}],
        "windows":[
            {"id":"{d}","pid":10,"kind":"desktop","x":0,"y":0,"w":1600,"h":1000,"fullscreen":false,"minimized":false,"here":true,"moving":false},
            {"id":"{a}","pid":11,"kind":"app","x":100,"y":80,"w":640,"h":480,"fullscreen":false,"minimized":false,"here":true,"moving":false},
            {"id":"{m}","pid":11,"kind":"app","x":0,"y":0,"w":300,"h":200,"fullscreen":false,"minimized":true,"here":true,"moving":false},
            {"id":"{e}","pid":12,"kind":"app","x":5,"y":5,"w":300,"h":200,"fullscreen":false,"minimized":false,"here":false,"moving":false},
            {"id":"{b}","pid":12,"kind":"app","x":400,"y":300,"w":500,"h":400,"fullscreen":false,"minimized":false,"here":true,"active":true,"moving":false},
            {"id":"{p}","pid":13,"kind":"above","x":20,"y":20,"w":200,"h":60,"fullscreen":false,"minimized":false,"here":true,"moving":false},
            {"id":"{o}","pid":99,"kind":"app","x":0,"y":0,"w":1600,"h":1000,"fullscreen":false,"minimized":false,"here":true,"moving":false},
            {"id":"{k}","pid":10,"kind":"dock","x":0,"y":956,"w":1600,"h":44,"fullscreen":false,"minimized":false,"here":true,"moving":false}
        ],"t":1766700000000}"#;

    #[test]
    fn a_maximised_window_hides_the_desktop_and_a_screens_corner_names_it() {
        let mut windows = Windows::new(99);
        let mut list: Report = serde_json::from_str(LIST).unwrap();
        let screen = Rect::new(0.0, 0.0, 1600.0, 1000.0);
        windows.report(list.clone(), 0.0);
        assert!(!windows.hides_desktop(&screen));
        let big = list.windows.iter_mut().find(|w| w.id == "{b}").unwrap();
        (big.x, big.y, big.w, big.h) = (0.0, 0.0, 1600.0, 956.0);
        windows.report(list, 1.0);
        assert!(windows.hides_desktop(&screen));
        windows.showing_desktop = true;
        assert!(!windows.hides_desktop(&screen));
        assert_eq!(windows.screen_at(0.0, 0.4), Some("Virtual-1"));
        assert_eq!(windows.screen_at(1600.0, 0.0), None);
    }

    fn frames(s: &Snapshot) -> Vec<(u32, [f64; 4])> {
        s.windows
            .iter()
            .map(|w| {
                let f = w.frame;
                (w.id, [f.x, f.y, f.width, f.height])
            })
            .collect()
    }

    const SCREEN: Rect = Rect::new(0.0, 0.0, 1600.0, 1000.0);

    fn listed() -> (Windows, Report) {
        let mut windows = Windows::new(99);
        let report: Report = serde_json::from_str(LIST).unwrap();
        windows.report(report.clone(), 1.0);
        (windows, report)
    }

    /// Window `id` of `report`, changed by `edit`.
    fn with(report: &Report, id: &str, edit: impl FnOnce(&mut Reported)) -> Report {
        let mut report = report.clone();
        edit(report.windows.iter_mut().find(|w| w.id == id).unwrap());
        report
    }

    #[test]
    fn a_list_becomes_app_windows_front_to_back() {
        let (mut windows, _) = listed();
        let s = windows.snapshot(2.0);
        assert_eq!(
            frames(&s),
            [
                (6, [20.0, 20.0, 200.0, 60.0]),
                (5, [400.0, 300.0, 500.0, 400.0]),
                (2, [100.0, 80.0, 640.0, 480.0]),
            ]
        );
        assert_eq!(s.panels, [6]);
        assert_eq!(s.held, [4]);
        assert_eq!(s.minimised, [3]);
        assert_eq!(windows.active(), Some(5));
        assert_eq!(windows.screen("Virtual-1"), Some(SCREEN));
        assert_eq!(windows.screen("DP-1"), None);
        let [x, y] = windows.screen("Virtual-1").map(|s| [s.x, s.y]).unwrap();
        assert_eq!(windows.screen_at(x, y), Some("Virtual-1"));
        windows.set_keys(vec![("Virtual-1".into(), "ab-cd-0".into())]);
        assert_eq!(windows.screen("ab-cd-0"), Some(SCREEN));
        assert_eq!(windows.screen_at(x, y), Some("ab-cd-0"));
    }

    #[test]
    fn the_windows_on_show_can_be_stowed_and_the_one_in_front_comes_back_last() {
        let (mut windows, report) = listed();
        assert_eq!(windows.on_show(), ["{a}", "{b}", "{p}"]);
        assert_eq!(windows.front_id(), Some("{b}"));
        let script = stowing(&windows.on_show(), true, None).source;
        assert!(script.contains(r#"of ["{a}","{b}","{p}"])"#) && script.contains("= true;"));
        assert!(script.contains("find(null)"));
        let script = stowing(&[], false, windows.front_id()).source;
        assert!(script.contains("= false;") && script.contains(r#"find("{b}")"#));
        windows.report(with(&report, "{b}", |w| w.active = false), 2.0);
        assert_eq!(windows.front_id(), None);
    }

    #[test]
    fn kwin_tells_which_script_numbers_are_taken() {
        let told = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN" "">
<node>
  <interface name="org.kde.kwin.Scripting">
    <method name="loadScript"/>
  </interface>
  <node name="Script1"/>
  <node name="Script12"/>
</node>"#;
        assert_eq!(numbers(told), [1, 12]);
        assert!(numbers("<node/>").is_empty());
    }

    #[test]
    fn a_moving_window_is_dated_by_its_last_move_and_a_still_one_by_the_clock() {
        let (mut windows, report) = listed();
        let mut window = report.windows[1].clone();
        window.x = 130.0;
        assert!(windows.moved(window.clone(), 5.0));
        let seen = |s: Snapshot| s.windows.iter().map(|w| w.seen).collect::<Vec<_>>();
        assert_eq!(seen(windows.snapshot(5.01)), [5.01, 5.01, 5.0]);
        assert_eq!(seen(windows.snapshot(5.1)), [5.1; 3]);
        // The same place again, moved or listed, doesn't count as a move.
        assert!(windows.moved(window.clone(), 5.2));
        windows.report(with(&report, "{a}", |w| w.x = 130.0), 5.3);
        assert_eq!(seen(windows.snapshot(5.3)), [5.3; 3]);
        let trail = windows.snapshot(5.3).trail;
        assert_eq!(
            trail.iter().map(|w| (w.id, w.seen)).collect::<Vec<_>>(),
            [(2, 5.0), (2, 5.2)]
        );
    }

    #[test]
    fn a_move_before_any_list_is_refused() {
        let mut windows = Windows::new(99);
        let (_, report) = listed();
        assert!(!windows.moved(report.windows[1].clone(), 0.0));
        assert!(windows.snapshot(0.0).windows.is_empty());
    }

    #[test]
    fn kept_windows_keep_their_ids_and_new_ones_get_unused_ids() {
        let (mut windows, mut report) = listed();
        report.windows.retain(|w| w.id != "{b}");
        let mut new = report.windows[1].clone();
        new.id = "{n}".into();
        report.windows.push(new);
        windows.report(report, 2.0);
        let ids: Vec<_> = windows.snapshot(2.0).windows.iter().map(|w| w.id).collect();
        assert_eq!(ids, [8, 6, 2]);
    }

    #[test]
    fn only_a_shown_window_that_fills_the_screen_is_full_screen() {
        let (mut windows, report) = listed();
        assert!(!windows.full_screen(&SCREEN));
        let full = with(&report, "{b}", |w| {
            (w.x, w.y, w.w, w.h, w.fullscreen) = (0.0, 0.0, 1600.0, 1000.0, true);
        });
        windows.report(full.clone(), 2.0);
        assert!(windows.full_screen(&SCREEN));
        assert!(!windows.full_screen(&Rect::new(1600.0, 0.0, 1600.0, 1000.0)));
        windows.report(with(&full, "{b}", |w| w.minimized = true), 3.0);
        assert!(!windows.full_screen(&SCREEN));
        windows.report(with(&full, "{b}", |w| w.here = false), 4.0);
        assert!(!windows.full_screen(&SCREEN));
        windows.report(full, 5.0);
        windows.showing_desktop = true;
        assert!(!windows.full_screen(&SCREEN));
    }

    #[test]
    fn showing_the_desktop_holds_the_snow_of_every_window() {
        let (mut windows, _) = listed();
        windows.showing_desktop = true;
        let s = windows.snapshot(2.0);
        assert!(s.windows.is_empty() && s.panels.is_empty());
        assert_eq!((s.held, s.minimised), (vec![6, 5, 4, 2], vec![3]));
        assert!(windows.panel(&SCREEN).is_some(), "the panel stays");
        windows.showing_desktop = false;
        assert_eq!(windows.snapshot(3.0).windows.len(), 3);
    }

    #[test]
    fn a_panel_catches_snow_where_plasma_draws_it() {
        let (mut windows, report) = listed();
        let bar = |rect, gap| Some(Bar { rect, gap });
        let flat = Rect::new(0.0, 956.0, 1600.0, 44.0);
        assert_eq!(windows.panel(&SCREEN), bar(flat, 0.0));
        // As Plasma 6.8 reports its floating panel: 46 points high, 8 from every edge.
        let mut floating = with(&report, "{k}", |k| (k.y, k.h) = (938.0, 62.0));
        floating.screens[0].area = Some([0.0, 0.0, 1600.0, 954.0]);
        windows.report(floating.clone(), 2.0);
        assert_eq!(
            windows.panel(&SCREEN),
            bar(Rect::new(8.0, 946.0, 1584.0, 54.0), 8.0)
        );
        let near = with(&floating, "{b}", |w| (w.y, w.h) = (300.0, 654.0));
        windows.report(near, 3.0);
        assert_eq!(
            windows.panel(&SCREEN),
            bar(Rect::new(0.0, 954.0, 1600.0, 46.0), 0.0),
            "a window near it brings it down"
        );
        floating.screens[0].area = Some([0.0, 0.0, 1600.0, 1000.0]);
        windows.report(floating, 4.0);
        assert_eq!(windows.panel(&SCREEN), None, "one that hides itself");
    }

    #[test]
    fn a_dock_that_says_how_it_floats_is_taken_at_its_word() {
        let (mut windows, report) = listed();
        let mut dock = with(&report, "{k}", |k| {
            (k.x, k.y, k.w, k.h) = (500.0, 924.0, 600.0, 76.0);
            k.gap = Some(10.0);
        });
        dock.screens[0].area = Some([0.0, 32.0, 1600.0, 884.0]);
        windows.report(dock, 2.0);
        let rect = Rect::new(500.0, 924.0, 600.0, 76.0);
        assert_eq!(windows.panel(&SCREEN), Some(Bar { rect, gap: 10.0 }));
    }

    #[test]
    fn panels_at_the_top_and_the_sides_take_their_room() {
        let (mut windows, mut report) = listed();
        assert_eq!(windows.open(&SCREEN), SCREEN, "one at the bottom does not");
        report.screens[0] = Screen {
            x: 1600.0,
            area: Some([1650.0, 30.0, 1550.0, 926.0]),
            ..report.screens[0].clone()
        };
        windows.report(report, 2.0);
        let second = Rect {
            x: 1600.0,
            ..SCREEN
        };
        let open = Rect::new(50.0, 30.0, 1550.0, 970.0);
        assert_eq!(windows.open(&second), open);
        assert_eq!(windows.open(&SCREEN), SCREEN, "KWin has yet to tell");
    }

    #[test]
    fn only_a_shown_panel_at_the_bottom_of_its_screen_counts() {
        let (mut windows, report) = listed();
        for (x, y, w, h) in [(0.0, 0.0, 1600.0, 44.0), (0.0, 0.0, 44.0, 1000.0)] {
            windows.report(
                with(&report, "{k}", |k| (k.x, k.y, k.w, k.h) = (x, y, w, h)),
                2.0,
            );
            assert_eq!(windows.panel(&SCREEN), None, "at the top or on a side");
        }
        windows.report(with(&report, "{k}", |w| w.hidden = true), 3.0);
        assert_eq!(windows.panel(&SCREEN), None);
        // On the second screen it is in that screen's coordinates.
        let mut two = with(&report, "{k}", |w| w.x = 1600.0);
        two.screens.push(Screen {
            name: "Virtual-2".into(),
            x: 1600.0,
            area: Some([1600.0, 0.0, 1600.0, 956.0]),
            ..two.screens[0].clone()
        });
        windows.report(two, 4.0);
        assert_eq!(windows.panel(&SCREEN), None);
        let second = windows.screen("Virtual-2").unwrap();
        assert_eq!(
            windows.panel(&second).map(|bar| bar.rect),
            Some(Rect::new(0.0, 956.0, 1600.0, 44.0))
        );
    }

    #[test]
    fn the_scripts_name_the_service_they_report_to() {
        for (script, methods) in [
            (&WINDOWS, &["Windows", "Frame"][..]),
            (&POINTER, &["Pointer"]),
        ] {
            for name in [SERVICE, PATH, INTERFACE].iter().chain(methods) {
                let quoted = format!("\"{name}\"");
                assert!(script.source.contains(&quoted), "{}: {name}", script.name);
            }
        }
    }
}
