use super::placement::{Motion, free_x, saved_positions};
use super::{BTreeMap, Desk, Desks, Hold, Window, shelf};
use crate::{
    ObjectLayer, Rect,
    cat::{REACH, SIZES, box_room},
};

// At the size of the cat's rig.
const HALF: f64 = 46.0;
const HEIGHT: f64 = 35.5;
/// How far from its middle the cat leaps in from on the left and lands again on the right.
pub(crate) const LEAP: [f64; 2] = [112., 98.];
/// With room to stop and turn there as well.
const ROOM: [f64; 2] = [LEAP[0] + REACH + 18., LEAP[1] + REACH];

#[derive(Default)]
pub(super) struct Placement {
    enabled: bool,
    initial_x: Option<f64>,
    pub(super) saved_x: Option<f64>,
    target: Option<[f64; 2]>,
    pub(super) motion: Motion,
}

pub(super) struct Drag {
    offset: [f64; 2],
    at: [f64; 2],
    moved: bool,
}

pub(super) fn saved_x<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, f64>, D::Error> {
    saved_positions(deserializer, HALF * f64::from(*SIZES.start()) / 100.)
}

impl Desks {
    /// Cancel a box gesture even on a display whose rendering is paused.
    pub fn hide_cozy_box(&mut self) -> bool {
        let mut held = false;
        for (_, desk) in &mut self.desks {
            held |= desk.dragging_cozy_box();
            desk.set_cozy_box(false);
        }
        held
    }
}

impl Desk {
    pub fn set_cozy_box(&mut self, enabled: bool) {
        if self.cozy_box.enabled == enabled {
            return;
        }
        self.cozy_box.enabled = enabled;
        if !enabled {
            if self.dragging_cozy_box() {
                self.hold = None;
            }
            self.cozy_box.target = None;
            self.cozy_box.motion = Motion::default();
        }
    }

    /// Whether it is before the windows. In the hand it stays behind them if the cat is `inside`.
    pub fn cozy_box_front(&self, layer: ObjectLayer, inside: bool) -> bool {
        match layer {
            ObjectLayer::Front => true,
            ObjectLayer::Moving => self.dragging_cozy_box() && !inside,
            ObjectLayer::Behind => false,
        }
    }

    pub fn dragging_cozy_box(&self) -> bool {
        matches!(self.hold, Some(Hold::CozyBox(_)))
    }

    /// Bottom centre of cozy-box.svg in screen points.
    pub fn cozy_box_base(&self) -> Option<[f64; 2]> {
        Some(self.cozy_box.motion.shown(self.cozy_box.target?))
    }

    /// The same while it is neither held nor on its way.
    pub fn resting_cozy_box(&self) -> Option<[f64; 2]> {
        let rests = !self.dragging_cozy_box() && self.cozy_box.motion.is_over();
        self.cozy_box_base().filter(|_| rests)
    }

    /// Whether the front of the box hides a cat in it at `at`.
    pub(super) fn behind_box(&self, at: [f64; 2]) -> bool {
        self.cozy_box_base().is_some_and(|[x, y]| {
            let [across, up] = [at[0] - x, y - at[1]].map(|v| v / self.cat_size);
            // Its foot rises from the corner in front to both sides.
            let foot = if across < 14.5 {
                (14.5 - across) * 8.5 / 60.5
            } else {
                (across - 14.5) * 8.5 / 31.5
            };
            across.abs() <= HALF && (foot..foot + 19.).contains(&up)
        })
    }

    /// Its left and right end if it stands at height `y`.
    pub(super) fn box_span(&self, y: f64) -> Option<(f64, f64)> {
        self.cozy_box
            .target
            .filter(|at| at[1] == y)
            .map(|[x, _]| (x - self.box_half(), x + self.box_half()))
    }

    fn box_half(&self) -> f64 {
        HALF * self.cat_size
    }

    fn box_height(&self) -> f64 {
        HEIGHT * self.cat_size
    }

    /// Unbroken stretches of ground, excluding the rounded ends of the Dock.
    fn box_surfaces(&self) -> impl Iterator<Item = ([f64; 2], f64)> {
        let mut spans = [([0., self.width], self.floor), ([0.; 2], 0.), ([0.; 2], 0.)];
        if let Some(d) = self
            .last_dock
            .filter(|d| d.y + d.height > self.floor - self.box_height() && d.y < self.floor)
        {
            let end = d.x + d.width;
            spans[0] = ([0., d.x.min(self.width)], self.floor);
            spans[1] = ([end.max(0.), self.width], self.floor);
            if shelf(Some(d), self.floor).is_some() {
                let round = 0.25 * d.height;
                let left = if d.x > 0. { d.x + round } else { 0. };
                let right = if end < self.width {
                    end - round
                } else {
                    self.width
                };
                spans[2] = ([left, right], d.y);
            }
        }
        spans
            .into_iter()
            .filter(|([l, r], y)| r - l >= 2. * self.box_half() && *y >= self.box_height())
    }

    fn box_support(&self, x: f64) -> Option<[f64; 2]> {
        self.box_surfaces()
            .map(|([l, r], y)| [x.clamp(l + self.box_half(), r - self.box_half()), y])
            .min_by(|a, b| (a[0] - x).abs().total_cmp(&(b[0] - x).abs()))
    }

    fn first_box_x(&self, windows: &[Window]) -> Option<f64> {
        let spot = |windows| {
            self.spot_for_leaps(windows)
                .or_else(|| self.box_spot([self.box_half(); 2], false, windows))
        };
        spot(windows)
            .or_else(|| spot(&[]))
            .or_else(|| self.box_support(self.preferred_box_x()).map(|p| p[0]))
    }

    fn preferred_box_x(&self) -> f64 {
        self.width * 0.75
    }

    /// A free spot from which she can leap in and out of the box.
    fn spot_for_leaps(&self, windows: &[Window]) -> Option<f64> {
        let rooms = [ROOM, LEAP, [HALF; 2]].map(|room| room.map(|v| v * self.cat_size));
        let mut spots = rooms
            .into_iter()
            .filter_map(|room| self.box_spot(room, true, windows))
            .peekable();
        let first = spots.peek().copied();
        spots.find(|&x| x >= self.width * 0.5).or(first)
    }

    /// `room` to whatever stands or floats there. Her leaps only need the ground.
    fn box_spot(&self, room: [f64; 2], leaps: bool, windows: &[Window]) -> Option<f64> {
        let preferred = self.preferred_box_x();
        self.box_surfaces()
            .filter_map(|(ground, y)| {
                let least = box_room(ground, self.last_dock, self.floor, self.cat_size);
                let more = [0, 1].map(|i| (least[i] - room[i]).max(0.) * f64::from(leaps));
                let span = [ground[0] + more[0], ground[1] - more[1]];
                let height = self.box_height();
                let blocked = self.blocked(y, height, None, self.tree_bounds(), windows);
                free_x(preferred, span, room, blocked)
            })
            .min_by(|a, b| (a - preferred).abs().total_cmp(&(b - preferred).abs()))
    }

    /// Finds another place for a box that the user has not put anywhere, if the cat has grown too
    /// large to leap in and out of it there.
    pub(super) fn make_room_for_leaps(&mut self, windows: &[Window]) {
        let x = self
            .cozy_box
            .initial_x
            .filter(|_| self.cozy_box.saved_x.is_none());
        let Some([x, y]) = x.and_then(|x| self.box_support(x)) else {
            return;
        };
        let fits = self.box_surfaces().any(|(ground, at)| {
            let [before, after] = box_room(ground, self.last_dock, self.floor, self.cat_size);
            at == y && (ground[0] + before..=ground[1] - after).contains(&x)
        });
        if !fits {
            // Better behind a window than without a way out for her.
            self.cozy_box.initial_x = self
                .spot_for_leaps(windows)
                .or_else(|| self.spot_for_leaps(&[]))
                .or_else(|| self.first_box_x(windows));
        }
    }

    fn box_target(&self) -> Option<[f64; 2]> {
        if let Some(Hold::CozyBox(drag)) = &self.hold {
            let [x, y] = drag.at;
            let [supported, bottom] = self.box_support(x)?;
            let (half, height) = (self.box_half(), self.box_height());
            // The hand can cross a Dock end freely above its top.
            if self.last_dock.is_some_and(|dock| y <= dock.y) {
                return Some([x.clamp(half, self.width - half), y.max(height)]);
            }
            return Some([supported, y.clamp(height, bottom)]);
        }
        self.box_support(self.cozy_box.saved_x.or(self.cozy_box.initial_x)?)
    }

    pub(super) fn box_after_dock(&mut self, from: Option<[f64; 2]>) {
        if !self.cozy_box.enabled {
            return;
        }
        let target = self.box_target();
        if target.is_none() && self.dragging_cozy_box() {
            self.hold = None;
        }
        self.cozy_box.target = target;
        self.cozy_box.motion.moved(from, target, [0.; 2]);
    }

    pub(super) fn step_box(&mut self, dt: f64, windows: &[Window]) {
        if !self.cozy_box.enabled {
            return;
        }
        if self.cozy_box.target.is_none() {
            if self.cozy_box.saved_x.is_none() && self.cozy_box.initial_x.is_none() {
                self.cozy_box.initial_x = self.first_box_x(windows);
            }
            self.cozy_box.target = self.box_target();
        }
        let half = self.box_half();
        self.cozy_box.motion.step_around(
            dt,
            self.cozy_box.target,
            shelf(self.last_dock, self.floor),
            [half; 2],
        );
    }

    /// Where it can be taken hold of, from the rim down.
    pub fn cozy_box_bands(&self) -> impl Iterator<Item = Rect> {
        // Inset the sloped rim and base. Leave the contact shadow click-through.
        const BANDS: [(f64, f64, f64, f64); 7] = [
            (35., 32., -16., -11.),
            (32., 29., -26., 8.),
            (29., 26., -36., 28.),
            (26., 8.5, -46., 46.),
            (8.5, 6., -28., 36.),
            (6., 3., -6., 25.),
            (3., 1., 8., 18.),
        ];
        let base = self.cozy_box_base().filter(|_| !self.unseen.cozy_box);
        let size = self.cat_size;
        base.into_iter().flat_map(move |[x, y]| {
            BANDS.map(|(top, bottom, left, right)| {
                let band = Rect::new(left, -top, right - left, top - bottom).scaled(size);
                Rect::new(x + band.x, y + band.y, band.width, band.height)
            })
        })
    }

    pub fn cozy_box_hit(&self, at: [f64; 2]) -> Option<Rect> {
        self.cozy_box_bands().find(|band| band.contains(at))
    }

    pub(super) fn grab_box(&mut self, at: [f64; 2]) -> bool {
        if self.cozy_box_hit(at).is_none() {
            return false;
        }
        let base = self.cozy_box_base().unwrap();
        self.hold = Some(Hold::CozyBox(Drag {
            offset: [base[0] - at[0], base[1] - at[1]],
            at: base,
            moved: false,
        }));
        self.cozy_box.target = Some(base);
        self.cozy_box.motion = Motion::at_rest();
        true
    }

    pub(super) fn drag_box(&mut self, at: [f64; 2]) {
        let shown = self.cozy_box_base();
        let Some(Hold::CozyBox(drag)) = &mut self.hold else {
            return;
        };
        if at.iter().all(|v| v.is_finite()) {
            let was = drag.at;
            drag.at = [at[0] + drag.offset[0], at[1] + drag.offset[1]];
            let push = std::array::from_fn(|i| (drag.at[i] - was[i]).abs() + 1.);
            drag.moved = true;
            let target = self.box_target();
            self.cozy_box.target = target;
            self.cozy_box.motion.moved(shown, target, push);
            self.cozy_box.motion.by_hand = !self.cozy_box.motion.is_over();
        }
    }

    pub(super) fn release_box(&mut self, drag: Drag) {
        let shown = self.cozy_box_base();
        if drag.moved
            && let Some([x, _]) = self.box_support(drag.at[0])
        {
            self.cozy_box.saved_x = Some(x);
            self.unsaved = true;
        }
        self.box_after_dock(shown);
        self.cozy_box.motion.by_hand = !self.cozy_box.motion.is_over();
    }
}

#[cfg(test)]
mod tests;
