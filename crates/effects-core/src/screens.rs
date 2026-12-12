//! Screen geometry, arrangement changes, window snapshots and pause signals.

use std::collections::VecDeque;

use crate::{Rect, Window};

/// The latest poll's app windows (layer 0).
#[derive(Default)]
pub struct Snapshot {
    /// On screen, front to back, in global coordinates with the origin at the top-left of the
    /// main screen.
    pub windows: Vec<Window>,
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
        let (here, elsewhere): (Vec<&Window>, Vec<&Window>) =
            self.windows.iter().partition(|w| w.frame.intersects(frame));
        let windows = here
            .into_iter()
            .map(|w| Window {
                frame: w.frame.relative_to(frame),
                ..*w
            })
            .collect();
        let held = self
            .held
            .iter()
            .copied()
            .chain(elsewhere.iter().map(|w| w.id));
        (windows, held.collect())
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
pub fn unchanged(before: &[Placement], now: &[Placement]) -> Vec<Option<usize>> {
    now.iter()
        .map(|screen| before.iter().position(|b| b == screen))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn kept_pieces_come_from_the_old_screens_and_the_rest_are_left_over() {
        let slots = vec![Slot::Kept(2), Slot::New("d"), Slot::Kept(0)];
        let (pieces, left) = Slot::assemble(vec!["a", "b", "c"], slots);
        assert_eq!(pieces, ["c", "d", "a"]);
        assert_eq!(left, ["b"]);
    }
}
