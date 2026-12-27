//! The strip a snowplow or a visitor crosses: the top of the bottom Dock, the floor, or for a
//! visitor the floor on one side of the Dock.

use crate::objects::{settle, support_moved};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lane {
    pub left: f64,
    pub right: f64,
    pub y: f64,
    pub dock: bool,
    /// The floor between the Dock and one side of the screen.
    pub beside: bool,
}

impl Lane {
    pub fn length(self) -> f64 {
        self.right - self.left
    }
}

/// How long a crossing of the floor takes to fade when the Dock comes up under it.
const FADE: f64 = 0.25;

/// The lane of a crossing under way.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Track {
    pub began: Lane,
    pub lane: Lane,
    /// How much of it still shows.
    pub shown: f64,
    falling: f64,
}

impl Track {
    pub fn new(lane: Lane) -> Self {
        Self {
            began: lane,
            lane,
            shown: 1.,
            falling: 0.,
        }
    }

    /// Follows the surface, `now` being the lane a new crossing would take. What began on a Dock
    /// that leaves comes down with everything else and goes on between the same ends, until the
    /// Dock lifts it again. `false` once it is over: its Dock sank by more than its items can move
    /// it, or it faded.
    pub fn follow(&mut self, now: Lane, dt: f64) -> bool {
        let was = self.lane;
        if self.shown < 1. || now.dock && !self.began.dock {
            self.shown -= dt / FADE;
            return self.shown > 0.;
        }
        let sank = was.dock && now.dock && self.landed() && now.y > was.y;
        if sank && support_moved(true, now.y - self.began.y) {
            return false;
        }
        self.lane = now;
        if self.began.dock && !now.dock {
            (self.lane.left, self.lane.right) = (was.left, was.right);
        }
        if was.dock != now.dock || self.falling > 0. {
            self.lane.y = settle(was.y, &mut self.falling, now.y, dt);
        }
        true
    }

    /// Whether it touches the surface.
    pub fn landed(&self) -> bool {
        self.falling == 0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1. / 60.;
    const DOCK: Lane = Lane {
        left: 400.,
        right: 1100.,
        y: 916.,
        dock: true,
        beside: false,
    };
    const FLOOR: Lane = Lane {
        left: 0.,
        right: 1512.,
        y: 982.,
        dock: false,
        beside: false,
    };

    #[test]
    fn a_crossing_comes_down_with_the_dock_and_goes_up_with_it_again() {
        let mut track = Track::new(DOCK);
        assert!(track.follow(DOCK, DT));
        let mut y = DOCK.y;
        let mut frames = 0;
        while y < FLOOR.y {
            assert!(track.follow(FLOOR, DT));
            let lane = track.lane;
            assert_eq!((lane.left, lane.right, lane.dock), (400., 1100., false));
            assert!(lane.y > y);
            (y, frames) = (lane.y, frames + 1);
        }
        // A free fall over the height of the Dock.
        assert!((15..18).contains(&frames), "{frames}");
        assert!(track.follow(FLOOR, DT) && track.lane.y == FLOOR.y);
        for y in [980., 950., 918., 916., 917.] {
            assert!(track.follow(Lane { y, ..DOCK }, DT));
            assert_eq!(track.lane, Lane { y, ..DOCK });
        }
        assert!(!track.follow(Lane { y: 930., ..DOCK }, DT));
    }

    #[test]
    fn a_dock_that_turns_back_catches_what_is_still_falling() {
        let mut track = Track::new(DOCK);
        for _ in 0..8 {
            assert!(track.follow(FLOOR, DT));
        }
        let falling = track.lane.y;
        assert!(track.follow(Lane { y: 970., ..DOCK }, DT));
        assert!(track.lane.dock && track.lane.y > falling && track.lane.y < 970.);
        for _ in 0..8 {
            assert!(track.follow(Lane { y: 940., ..DOCK }, DT));
        }
        assert_eq!(track.lane.y, 940.);
    }

    #[test]
    fn a_crossing_of_the_floor_fades_where_it_is_as_a_dock_comes_up() {
        let mut track = Track::new(FLOOR);
        assert!(track.follow(FLOOR, DT) && track.shown == 1.);
        for i in 1..15 {
            assert!(track.follow(DOCK, DT));
            assert!((track.shown - (1. - f64::from(i) / 15.)).abs() < 1e-9);
            assert_eq!(track.lane, FLOOR);
        }
        assert!(!track.follow(DOCK, DT + 1e-9));
    }
}
