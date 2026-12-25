//! Window frames from KWin. A script loaded into KWin at run time reports every window over
//! D-Bus: a full list when windows come, go or restack, and one window as it moves.

use std::collections::HashMap;

use effects_core::screens::Snapshot;
use effects_core::{Rect, Window};
use serde::Deserialize;

#[cfg(target_os = "linux")]
mod bus;
#[cfg(target_os = "linux")]
pub use bus::{Event, Feed};

pub const SCRIPT: &str = include_str!("kwin/windows.js");
pub const SERVICE: &str = "app.getmistle.mistle";
pub const PATH: &str = "/app/getmistle/mistle/Windows";
pub const INTERFACE: &str = "app.getmistle.mistle.Windows";
/// The name KWin keeps the script under, so a later run can unload one a crash left behind.
pub const PLUGIN: &str = "mistle-windows";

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
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub fullscreen: bool,
    pub minimized: bool,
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
    pub scale: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Report {
    pub screens: Vec<Screen>,
    /// Back to front.
    pub windows: Vec<Reported>,
    pub t: f64,
}

/// KWin's latest word on every window, with the small ids the shared crates use.
pub struct Windows {
    own_pid: u32,
    ids: HashMap<String, u32>,
    next_id: u32,
    latest: Vec<Reported>,
}

impl Windows {
    pub fn new(own_pid: u32) -> Self {
        Self {
            own_pid,
            ids: HashMap::new(),
            next_id: 1,
            latest: Vec::new(),
        }
    }

    pub fn report(&mut self, report: Report) {
        self.ids
            .retain(|id, _| report.windows.iter().any(|w| &w.id == id));
        self.latest = report.windows;
    }

    /// Takes one window's new frame; false when no list has named it yet.
    pub fn moved(&mut self, window: Reported) -> bool {
        match self.latest.iter_mut().find(|w| w.id == window.id) {
            Some(known) => {
                *known = window;
                true
            }
            None => false,
        }
    }

    /// The window with the keyboard, by its small id, once a snapshot has named it.
    pub fn active(&self) -> Option<u32> {
        let w = self.latest.iter().find(|w| w.active)?;
        self.ids.get(&w.id).copied()
    }

    /// App windows front to back. Windows elsewhere are held so their snow waits.
    pub fn snapshot(&mut self, seen: f64) -> Snapshot {
        let mut snapshot = Snapshot::default();
        for w in self.latest.iter().rev() {
            if w.pid == self.own_pid || !matches!(w.kind, Kind::App | Kind::Above) {
                continue;
            }
            let id = *self.ids.entry(w.id.clone()).or_insert_with(|| {
                self.next_id += 1;
                self.next_id - 1
            });
            if w.minimized {
                snapshot.minimised.push(id);
            } else if !w.here {
                snapshot.held.push(id);
            } else {
                snapshot.windows.push(Window {
                    id,
                    frame: Rect::new(w.x, w.y, w.w, w.h),
                    seen,
                });
                if w.kind == Kind::Above {
                    snapshot.panels.push(id);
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
    const LIST: &str = r#"{"screens":[{"name":"Virtual-1","x":0,"y":0,"w":1600,"h":1000,"scale":1}],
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

    fn frames(s: &Snapshot) -> Vec<(u32, [f64; 4])> {
        s.windows
            .iter()
            .map(|w| {
                let f = w.frame;
                (w.id, [f.x, f.y, f.width, f.height])
            })
            .collect()
    }

    #[test]
    fn a_list_becomes_app_windows_front_to_back() {
        let mut windows = Windows::new(99);
        windows.report(serde_json::from_str(LIST).unwrap());
        let s = windows.snapshot(2.0);
        // Ids go out front to back, held and minimised windows included.
        assert_eq!(
            frames(&s),
            [
                (1, [20.0, 20.0, 200.0, 60.0]),
                (2, [400.0, 300.0, 500.0, 400.0]),
                (5, [100.0, 80.0, 640.0, 480.0]),
            ]
        );
        assert_eq!(s.panels, [1]);
        assert_eq!(s.held, [3]);
        assert_eq!(s.minimised, [4]);
        assert!(s.windows.iter().all(|w| w.seen == 2.0));
        assert_eq!(windows.active(), Some(2));
    }

    #[test]
    fn a_move_changes_one_frame_and_keeps_ids() {
        let mut windows = Windows::new(99);
        windows.report(serde_json::from_str(LIST).unwrap());
        let before = windows.snapshot(0.0);
        let moved = r#"{"id":"{a}","pid":11,"kind":"app","x":130,"y":90,"w":640,"h":480,
            "fullscreen":false,"minimized":false,"here":true,"moving":true,"t":1766700000016}"#;
        assert!(windows.moved(serde_json::from_str(moved).unwrap()));
        let after = windows.snapshot(0.0);
        assert_eq!(frames(&after)[..2], frames(&before)[..2]);
        assert_eq!(frames(&after)[2], (5, [130.0, 90.0, 640.0, 480.0]));
    }

    #[test]
    fn a_move_before_any_list_is_refused() {
        let mut windows = Windows::new(99);
        let moved: Reported = serde_json::from_str(
            r#"{"id":"{a}","pid":11,"kind":"app","x":1,"y":2,"w":3,"h":4,
            "fullscreen":false,"minimized":false,"here":true,"moving":true}"#,
        )
        .unwrap();
        assert!(!windows.moved(moved));
        assert!(windows.snapshot(0.0).windows.is_empty());
    }

    #[test]
    fn closed_windows_free_their_ids_and_new_ones_get_fresh_ids() {
        let mut windows = Windows::new(99);
        let mut report: Report = serde_json::from_str(LIST).unwrap();
        windows.report(report.clone());
        windows.snapshot(0.0);
        report.windows.retain(|w| w.id != "{b}");
        let mut new = report.windows[1].clone();
        new.id = "{n}".into();
        report.windows.push(new);
        windows.report(report);
        let s = windows.snapshot(0.0);
        assert!(!windows.ids.contains_key("{b}"));
        assert_eq!(
            s.windows[0].id, 6,
            "the newest window is in front with an unused id"
        );
        assert_eq!(s.windows[2].id, 5, "the kept window keeps its id");
    }

    #[test]
    fn the_script_names_the_service_it_reports_to() {
        for name in [SERVICE, PATH, INTERFACE] {
            assert!(SCRIPT.contains(&format!("\"{name}\"")), "{name}");
        }
        for method in ["\"Windows\"", "\"Frame\""] {
            assert!(SCRIPT.contains(method), "{method}");
        }
    }
}
