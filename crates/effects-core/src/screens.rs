//! Screen geometry, arrangement changes, window snapshots and pause signals.

use std::collections::{BTreeMap, VecDeque};

use crate::{Rect, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Display {
    pub vendor: u32,
    pub model: u32,
    pub serial: u32,
    pub unit: u32,
    pub id: u32,
}

/// Only collisions need a record. Remember which connection owns the old key
/// so unplugging it never gives that key to its twin.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DisplayKeys(BTreeMap<String, u32>);

impl DisplayKeys {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Notes where the screen is that goes by `key` without a serial.
    pub fn note_place(&mut self, key: &str, id: u32) {
        self.0.insert(format!("{key}/at"), id);
    }

    /// Where that screen was last.
    pub fn place(&self, key: &str) -> Option<u32> {
        self.0.get(&format!("{key}/at")).copied()
    }

    pub fn resolve(&mut self, before: &[Display], now: &[Display]) -> Vec<String> {
        let mut keys = Vec::with_capacity(now.len());
        for (i, &d) in now.iter().enumerate() {
            let family = |s: &Display| (s.vendor, s.model, s.serial);
            let peers = now.iter().filter(|s| family(s) == family(&d));
            let mut key = format!("{:x}-{:x}-{:x}", d.vendor, d.model, d.serial);
            let units = peers.clone().map(|s| {
                let connected = before
                    .iter()
                    .any(|old| family(old) == family(s) && old.unit == s.unit);
                (!connected, s.unit)
            });
            if self.secondary(&key, d.unit, units) {
                key.push_str(&format!("-u{:x}", d.unit));
            }
            let ids = peers
                .filter(|s| s.unit == d.unit)
                .map(|s| (!before.contains(s), s.id));
            if self.secondary(&format!("{key}/unit-{:x}", d.unit), d.id, ids) {
                key.push_str(&format!("-d{:x}", d.id));
            }
            // Even a missing connection ID must not alias two live desks.
            let duplicate = now[..i].iter().filter(|&&other| other == d).count();
            if duplicate != 0 {
                key.push_str(&format!("-n{duplicate}"));
            }
            keys.push(key);
        }
        keys
    }

    fn secondary(
        &mut self,
        key: &str,
        value: u32,
        peers: impl Iterator<Item = (bool, u32)> + Clone,
    ) -> bool {
        if let Some(&primary) = self.0.get(key) {
            return primary != value;
        }
        if !peers.clone().any(|(_, other)| other != value) {
            return false;
        }
        // Prefer an already connected screen, then the lowest unit, independent of list order.
        let primary = peers.min().map_or(value, |(_, number)| number);
        self.0.insert(key.to_owned(), primary);
        primary != value
    }
}

/// The latest poll's app windows and the panels floating over them.
#[derive(Default)]
pub struct Snapshot {
    /// On screen, front to back, in global coordinates with the origin at the top-left of the
    /// main screen.
    pub windows: Vec<Window>,
    /// Those of `windows` that float over the others: they hide what is behind them, but catch no
    /// snow and carry nothing.
    pub panels: Vec<u32>,
    /// Off screen but not closed: hidden, on another Space, or minimised unless Accessibility
    /// says so.
    pub held: Vec<u32>,
    /// Lately found minimised through Accessibility: their piles spill.
    pub minimised: Vec<u32>,
    /// Recent readings of the window under a press, oldest first: frames may come too far apart
    /// to tell a throw.
    pub trail: VecDeque<Window>,
}

/// Readings kept in the trail; a quarter second at the press interval.
pub const TRAIL: usize = 16;

impl Snapshot {
    /// The windows on the screen at `frame`, in its coordinates, and the ids of those waiting off
    /// it: held, or open but elsewhere, so that their piles wait instead of dropping as if closed.
    pub fn on(&self, frame: &Rect) -> (Vec<Window>, Vec<u32>) {
        let mut local = Self::default();
        self.project(frame, &mut local);
        (local.windows, local.held)
    }

    /// Reuses a screen's storage across frames so the poller can unlock before simulation.
    pub fn project(&self, frame: &Rect, local: &mut Self) {
        let relative = |w: &Window| Window {
            frame: w.frame.relative_to(frame),
            ..*w
        };
        local.panels.clone_from(&self.panels);
        local.held.clone_from(&self.held);
        local.minimised.clone_from(&self.minimised);
        local.windows.clear();
        for w in &self.windows {
            if w.frame.intersects(frame) {
                local.windows.push(relative(w));
            } else if !self.panels.contains(&w.id) {
                local.held.push(w.id);
            }
        }
        local.trail.clear();
        local.trail.extend(self.trail.iter().map(relative));
    }

    pub fn note(&mut self, reading: Window) {
        if self.trail.len() == TRAIL {
            self.trail.pop_front();
        }
        self.trail.push_back(reading);
    }
}

/// A screen in window list coordinates, and the height of its menu bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub frame: Rect,
    pub menu_bar: f64,
}

/// What one poll saw on a screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signals {
    /// An app window spans the screen from the menu bar's bottom edge to the screen's, as a
    /// full-screen window does. A maximised window stops at the Dock.
    pub covered: bool,
    /// Mission Control or Show Desktop is up.
    pub overview: bool,
    /// The full-screen window over this screen has all but finished sliding off it.
    pub leaving: bool,
}

/// A screen's piece of an overlay after the screens change: kept from the old screen at an index,
/// when that screen is unchanged, or new.
pub enum Slot<T> {
    Kept(usize),
    New(T),
}

impl<T> Slot<T> {
    /// The pieces in the order of `slots`, kept ones taken from `old`; and the old ones left over.
    pub fn assemble(old: Vec<T>, slots: Vec<Self>) -> (Vec<T>, Vec<T>) {
        let mut old: Vec<Option<T>> = old.into_iter().map(Some).collect();
        let pieces = slots
            .into_iter()
            .map(|slot| match slot {
                Slot::Kept(i) => old[i].take().expect("each old piece kept once"),
                Slot::New(piece) => piece,
            })
            .collect();
        (pieces, old.into_iter().flatten().collect())
    }
}

/// A screen's display, frame and scale.
pub type Placement = (u32, [f64; 4], f64);

/// For each screen of `now`, the screen of `before` it is unchanged from, if any.
pub fn unchanged<T: PartialEq>(before: &[T], now: &[T]) -> Vec<Option<usize>> {
    now.iter()
        .map(|screen| {
            let index = before.iter().position(|b| b == screen)?;
            let ambiguous = before[index + 1..].contains(screen)
                || now.iter().filter(|s| *s == screen).nth(1).is_some();
            (!ambiguous).then_some(index)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_display_keys_keep_the_legacy_format_across_connection_changes() {
        let mut keys = DisplayKeys::default();
        let a = Display {
            vendor: 0xab,
            model: 0x11,
            serial: 0,
            unit: 2,
            id: 4,
        };
        let b = Display { serial: 0xc0, ..a };
        assert_eq!(keys.resolve(&[], &[a, b]), ["ab-11-0", "ab-11-c0"]);
        assert_eq!(
            keys.resolve(
                &[a],
                &[Display {
                    unit: 5,
                    id: 8,
                    ..a
                }]
            ),
            ["ab-11-0"]
        );
        assert!(keys.is_empty());
    }

    #[test]
    fn twins_keep_separate_desks_across_reordering_restart_and_unplugging() {
        let a = Display {
            vendor: 1,
            model: 2,
            serial: 0,
            unit: 7,
            id: 90,
        };
        let b = Display {
            unit: 3,
            id: 91,
            ..a
        };
        let mut keys = DisplayKeys::default();
        assert_eq!(keys.resolve(&[a], &[b, a]), ["1-2-0-u3", "1-2-0"]);
        let reconnected = Display { id: 42, ..a };
        assert_eq!(
            DisplayKeys::default().resolve(&[a], &[b, reconnected]),
            ["1-2-0-u3", "1-2-0"]
        );
        let saved = serde_json::to_vec(&keys).unwrap();
        let mut keys: DisplayKeys = serde_json::from_slice(&saved).unwrap();
        let b = Display { id: 100, ..b };
        assert_eq!(keys.resolve(&[], &[b]), ["1-2-0-u3"]);
        assert_eq!(keys.resolve(&[b], &[a, b]), ["1-2-0", "1-2-0-u3"]);
        assert_eq!(
            DisplayKeys::default().resolve(&[], &[a, b]),
            ["1-2-0-u7", "1-2-0"]
        );
        assert_eq!(
            DisplayKeys::default().resolve(&[], &[b, a]),
            ["1-2-0", "1-2-0-u7"]
        );
    }

    #[test]
    fn identical_units_use_the_connection_id_then_an_ordinal_as_a_last_resort() {
        let mut keys = DisplayKeys::default();
        let a = Display {
            vendor: 1,
            model: 2,
            serial: 0,
            unit: 0,
            id: 0,
        };
        let b = Display { id: 10, ..a };
        assert_eq!(
            keys.resolve(&[], &[a, b, a]),
            ["1-2-0", "1-2-0-da", "1-2-0-n1"]
        );
        assert_eq!(keys.resolve(&[], &[b]), ["1-2-0-da"]);
    }

    #[test]
    fn windows_off_a_screen_wait_there_rather_than_close() {
        let at = |id, x| Window {
            id,
            frame: Rect::new(x, 0.0, 400.0, 300.0),
            seen: 0.0,
        };
        let snapshot = Snapshot {
            windows: vec![at(1, 100.0), at(2, 2000.0)],
            held: vec![3],
            ..Snapshot::default()
        };
        let (windows, held) = snapshot.on(&Rect::new(1512.0, 0.0, 1512.0, 982.0));
        let here: Vec<_> = windows.iter().map(|w| (w.id, w.frame.x)).collect();
        assert_eq!((here, held), (vec![(2, 488.0)], vec![3, 1]));
    }

    #[test]
    fn a_panel_keeps_its_place_among_the_windows_and_has_no_pile_to_wait_with() {
        let at = |id, x| Window {
            id,
            frame: Rect::new(x, 0.0, 400.0, 300.0),
            seen: 0.0,
        };
        let snapshot = Snapshot {
            windows: vec![at(5, 100.0), at(1, 0.0), at(6, 2000.0), at(2, 1900.0)],
            panels: vec![5, 6],
            ..Snapshot::default()
        };
        let screen = |x| Rect::new(x, 0.0, 1512.0, 982.0);
        let mut local = Snapshot::default();
        for (x, here, held) in [(0.0, [5, 1], [2]), (1512.0, [6, 2], [1])] {
            snapshot.project(&screen(x), &mut local);
            let ids: Vec<_> = local.windows.iter().map(|w| w.id).collect();
            assert_eq!((ids, &local.held[..]), (here.to_vec(), &held[..]));
            assert_eq!(local.panels, [5, 6]);
        }
    }

    #[test]
    fn projecting_again_replaces_all_readings_without_losing_window_order() {
        let frame = Rect::new(500.0, -100.0, 800.0, 600.0);
        let window = |id| Window {
            id,
            frame,
            seen: 1.0,
        };
        let mut snapshot = Snapshot {
            windows: vec![window(5), window(2)],
            panels: vec![5],
            held: vec![4],
            minimised: vec![7],
            ..Snapshot::default()
        };
        snapshot.note(window(5));
        let mut local = Snapshot::default();
        snapshot.project(&frame, &mut local);
        assert_eq!(
            local.windows.iter().map(|w| w.id).collect::<Vec<_>>(),
            [5, 2]
        );
        assert_eq!(local.trail[0].frame, Rect::new(0.0, 0.0, 800.0, 600.0));
        assert_eq!(
            (&local.panels[..], &local.minimised[..]),
            (&[5][..], &[7][..])
        );
        let storage = local.windows.capacity();
        Snapshot::default().project(&frame, &mut local);
        assert!(local.windows.is_empty() && local.held.is_empty() && local.panels.is_empty());
        assert!(local.trail.is_empty() && local.minimised.is_empty());
        assert_eq!(local.windows.capacity(), storage);
    }

    #[test]
    fn only_unchanged_screens_keep_their_overlays() {
        let built_in = (1, [0.0, 0.0, 1512.0, 982.0], 2.0);
        let external = (2, [1512.0, 0.0, 2560.0, 1440.0], 1.0);
        let both = [built_in, external];
        // Plugged in, then unplugged: the built-in screen stays.
        assert_eq!(unchanged(&[built_in], &both), [Some(0), None]);
        assert_eq!(unchanged(&both, &[built_in]), [Some(0)]);
        // Listed in another order.
        assert_eq!(unchanged(&both, &[external, built_in]), [Some(1), Some(0)]);
        // Rescaled, moved, or another display in the same place.
        for other in [
            (2, external.1, 2.0),
            (2, [-2560.0, 0.0, 2560.0, 1440.0], 1.0),
            (3, external.1, 1.0),
        ] {
            assert_eq!(unchanged(&both, &[built_in, other]), [Some(0), None]);
        }
    }

    #[test]
    fn ambiguous_placements_never_reuse_an_overlay_twice() {
        let one = (7, [-800., 0., 800., 600.], 2.);
        let other = (8, [0., 0., 800., 600.], 1.);
        assert_eq!(
            unchanged(&[one, other], &[one, other, one]),
            [None, Some(1), None]
        );
        assert_eq!(unchanged(&[one, one], &[one]), [None]);
    }

    #[test]
    fn kept_pieces_come_from_the_old_screens_and_the_rest_are_left_over() {
        let slots = vec![Slot::Kept(2), Slot::New("d"), Slot::Kept(0)];
        let (pieces, left) = Slot::assemble(vec!["a", "b", "c"], slots);
        assert_eq!(pieces, ["c", "d", "a"]);
        assert_eq!(left, ["b"]);
    }
}
