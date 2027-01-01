use super::{
    BTreeMap, Desk, Hold, Rect, Window,
    placement::{Motion, near_surface, saved_positions},
    shelf,
};
use crate::tree::{TreeGift, TreeGifts};

// assets/art/tree.svg is anchored at (65, 200).
const HALF: f64 = 65.0;
const TRUNK: f64 = 12.0;
const HEIGHT: f64 = 200.0;
const TOPPER: f64 = 19.0;
const MIN_SCALE: f64 = 0.60;
const MAX_SCALE: f64 = 1.50;
const SNAP: f64 = 8.0;
/// Where the lowest branches end, above the base.
const SKIRT: f64 = 38.0;

/// One side of the tree as a straight line up the branches, just inside their tips.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flank {
    pub base: [f64; 2],
    /// Half the width it would have at the base, and what it loses per point upwards.
    pub half: f64,
    pub slope: f64,
    /// Heights of the lowest branches and of the tip above the base.
    pub branches: [f64; 2],
}

impl Flank {
    /// Everything about it `by` times as large, its distance from the origin too.
    pub fn scaled(self, by: f64) -> Self {
        Self {
            base: self.base.map(|v| v * by),
            half: self.half * by,
            branches: self.branches.map(|h| h * by),
            ..self
        }
    }
}

pub(super) struct Placement {
    enabled: bool,
    star: bool,
    scale: f64,
    top_inset: f64,
    /// How far the trunk and the boxes reach to its left and right.
    foot: [f64; 2],
    initial_x: Option<f64>,
    // Only a completed drag belongs in a snapshot, including one triggered by another screen.
    pub(super) saved_x: Option<f64>,
    pub(super) saved_y: Option<f64>,
    /// Where a Dock that has left had pushed it to: it doesn't jump back.
    left_at: Option<f64>,
    pub(super) motion: Motion,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            enabled: false,
            star: false,
            scale: 1.0,
            top_inset: 0.0,
            foot: foot(TreeGifts::default().items()),
            initial_x: None,
            saved_x: None,
            saved_y: None,
            left_at: None,
            motion: Motion::default(),
        }
    }
}

pub(super) struct Drag {
    offset: [f64; 2],
    start_support: Option<f64>,
    target: Option<[f64; 2]>,
}

impl Drag {
    pub(super) fn move_to(&mut self, at: [f64; 2]) {
        if at.iter().all(|v| v.is_finite()) {
            let y = at[1] + self.offset[1];
            // After lifting off the Dock, crossing its old height should not pull us down.
            self.start_support = self.start_support.filter(|start| (y - start).abs() <= SNAP);
            self.target = Some([at[0] + self.offset[0], y]);
        }
    }
}

fn foot(gifts: &[TreeGift]) -> [f64; 2] {
    gifts.iter().fold([TRUNK; 2], |[left, right], gift| {
        let (x, half) = (f64::from(gift.x) - HALF, f64::from(gift.half_width()));
        [left.max(half - x), right.max(half + x)]
    })
}

fn fit(available: f64, length: f64) -> f64 {
    let scale = available / length;
    // Rounding the quotient up can make an exact fit fail a bounds check.
    if scale * length > available {
        scale * (1.0 - f64::EPSILON)
    } else {
        scale
    }
}

pub(super) fn saved_x<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, f64>, D::Error> {
    saved_positions(deserializer, HALF * MIN_SCALE)
}

pub(super) fn saved_y<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, f64>, D::Error> {
    saved_positions(deserializer, HEIGHT * MIN_SCALE)
}

impl Desk {
    /// Apply the shared design before stepping this display. Hiding cancels a pending drag.
    pub fn set_tree(&mut self, enabled: bool, star: bool) {
        self.tree.enabled = enabled;
        self.tree.star = star;
        if !enabled && matches!(self.hold, Some(Hold::Tree(_))) {
            self.hold = None;
        }
    }

    /// The boxes shown under the tree.
    pub fn set_tree_gifts(&mut self, gifts: &[TreeGift]) {
        let foot = foot(gifts);
        if self.tree.foot != foot {
            let shown = self.tree_base();
            self.tree.foot = foot;
            self.tree_moved(shown, [0.0; 2]);
        }
    }

    /// Requested size and menu bar clearance in screen points. Keep the base fixed.
    pub fn set_tree_layout(&mut self, scale: f64, top_inset: f64) {
        self.tree.scale = if scale.is_finite() {
            scale.clamp(MIN_SCALE, MAX_SCALE)
        } else {
            1.0
        };
        self.tree.top_inset = if top_inset.is_finite() {
            top_inset.max(0.0)
        } else {
            0.0
        };
    }

    fn art_height(&self) -> f64 {
        HEIGHT + if self.tree.star { TOPPER } else { 0.0 }
    }

    /// Use the largest size that fits anywhere on this display without covering the Dock.
    pub fn tree_scale(&self) -> f64 {
        let height = self.art_height();
        let mut limit =
            fit(self.width, 2.0 * HALF).min(fit(self.floor - self.tree.top_inset, height));
        if let Some(d) = self.last_dock {
            let beside = d.x.max(self.width - d.x - d.width);
            let above_or_below = (d.y - self.tree.top_inset).max(self.floor - d.y - d.height);
            limit = limit.min(fit(beside, 2.0 * HALF).max(fit(above_or_below, height)));
        }
        self.tree.scale.min(limit).max(MIN_SCALE)
    }

    /// How far it reaches to its left and right. A box can stand farther out than the branches.
    fn tree_reach(&self) -> [f64; 2] {
        self.tree.foot.map(|v| v.max(HALF) * self.tree_scale())
    }

    /// The outermost places for its middle. On a screen too narrow for all its boxes they hang
    /// over the sides, the branches never do.
    fn tree_limits(&self) -> [f64; 2] {
        let [left, right] = self.tree_reach();
        let half = HALF * self.tree_scale();
        // The sum of both can fit exactly while the difference rounds to less.
        if left <= self.width - right {
            [left, self.width - right]
        } else {
            [half, self.width - half]
        }
    }

    pub(super) fn reset_tree_position(&mut self) {
        self.tree.initial_x = None;
        self.unsaved |= self.tree.saved_x.take().is_some();
        self.tree.saved_y = None;
        (self.tree.left_at, self.tree.motion) = (None, Motion::default());
        if matches!(self.hold, Some(Hold::Tree(_))) {
            self.hold = None;
        }
    }

    /// Consult windows and snowballs only on first placement. A crowded desktop may leave
    /// enough of a gap to reach the trunk even if the outer branches are covered.
    pub(super) fn place_tree(&mut self, windows: &[Window]) {
        if matches!(self.hold, Some(Hold::Tree(_))) && self.tree_base().is_none() {
            self.hold = None;
        }
        if !self.tree.enabled || self.tree.saved_x.is_some() || self.tree.initial_x.is_some() {
            return;
        }
        let scale = self.tree_scale();
        let preferred = HALF * scale + 48.0;
        let Some([fallback, _]) = self.tree_position(preferred, None) else {
            return;
        };
        let find = |radius, windows: &[Window]| {
            self.spot(
                preferred,
                radius * scale,
                self.art_height() * scale,
                None,
                self.last_dock,
                windows,
            )
        };
        let spot = find(HALF, windows)
            .or_else(|| find(TRUNK, windows))
            .or_else(|| find(HALF, &[]));
        self.tree.initial_x = Some(spot.map_or(fallback, |[x, _]| x));
    }

    /// The Dock has changed from `was` under a tree shown at `stood`.
    pub(super) fn tree_after_dock(&mut self, stood: Option<[f64; 2]>, was: Option<Rect>) {
        let held = matches!(self.hold, Some(Hold::Tree(_)));
        self.tree.left_at = stood
            .filter(|_| !held && self.last_dock.is_none())
            .map(|at| at[0]);
        let aside = was.zip(self.last_dock).map_or(0.0, |(a, b)| {
            let left = a.x - b.x;
            left.abs().max((left + a.width - b.width).abs())
        });
        let top = |dock| shelf(dock, self.floor).map_or(self.floor, |d| d.y);
        let up = top(was) - top(self.last_dock);
        self.tree_moved(stood, [aside, up.max(0.0)]);
    }

    fn tree_moved(&mut self, from: Option<[f64; 2]>, push: [f64; 2]) {
        self.tree.motion.moved(from, self.tree_place(), push);
    }

    pub(super) fn settle_tree(&mut self, dt: f64) {
        if self.tree.motion.following_hand() {
            let target = self.tree_place();
            let reach = self.tree_reach();
            self.tree
                .motion
                .step_around(dt, target, shelf(self.last_dock, self.floor), reach);
        } else {
            self.tree.motion.step(dt);
        }
    }

    pub(super) fn tree_bounds(&self) -> Option<Rect> {
        let [x, y] = self.tree_base()?;
        let [left, right] = self.tree_reach();
        let height = self.art_height() * self.tree_scale();
        Some(Rect::new(x - left, y - height, left + right, height))
    }

    /// Bottom centre in screen points.
    pub fn tree_base(&self) -> Option<[f64; 2]> {
        self.tree_place().map(|place| self.tree.motion.shown(place))
    }

    /// Where it belongs. Apply temporary constraints only to what is shown.
    fn tree_place(&self) -> Option<[f64; 2]> {
        if !self.tree.enabled {
            return None;
        }
        if let Some(Hold::Tree(drag)) = &self.hold
            && drag.target.is_some()
        {
            return self.dragged_base(drag);
        }
        let tree = &self.tree;
        let x = tree.left_at.or(tree.saved_x).or(tree.initial_x)?;
        self.tree_position(x, tree.saved_y)
    }

    pub fn trunk(&self) -> Option<Rect> {
        let [x, y] = self.tree_base()?;
        let scale = self.tree_scale();
        Some(Rect::new(
            x - TRUNK * scale,
            y - HEIGHT * scale,
            2. * TRUNK * scale,
            HEIGHT * scale,
        ))
    }

    pub fn tree_flank(&self) -> Option<Flank> {
        let scale = self.tree_scale();
        Some(Flank {
            base: self.tree_base()?,
            half: 57.0 * scale,
            slope: 0.29,
            branches: [SKIRT, HEIGHT].map(|h| h * scale),
        })
    }

    fn dragged_base(&self, drag: &Drag) -> Option<[f64; 2]> {
        let [x, y] = drag.target?;
        // A horizontal sweep still moves between floor and Dock in either direction.
        let [x, base] = if y >= self.floor - 1.5 * SNAP || drag.start_support.is_some() {
            self.tree_position(x, None)?
        } else if let Some(d) = shelf(self.last_dock, self.floor)
            && y >= d.y - 1.5 * SNAP
            && x >= d.x
            && x <= d.x + d.width
        {
            self.tree_on_dock(x)
                .or_else(|| self.tree_position(x, None))?
        } else {
            return self.tree_position(x, Some(y));
        };
        let bottom = if base - y > 1.5 * SNAP {
            base
        } else {
            near_surface(y, base, SNAP * 0.75, SNAP * 1.5)
        };
        Some([x, bottom])
    }

    /// The nearest place to `x` where the trunk and all boxes stand on a Dock at the bottom.
    fn tree_on_dock(&self, x: f64) -> Option<[f64; 2]> {
        let d = shelf(self.last_dock, self.floor)?;
        let scale = self.tree_scale();
        // A quarter of its height in, a round end is only a point lower than the top.
        let [left, right] = self.tree.foot.map(|v| v * scale + 0.25 * d.height);
        let [mut lo, mut hi] = self.tree_limits();
        // Nothing falls off an end at the edge of the screen.
        if d.x > 0.0 {
            lo = lo.max(d.x + left);
        }
        if d.x + d.width < self.width {
            hi = hi.min(d.x + d.width - right);
        }
        let fits = lo <= hi && self.tree.top_inset + self.art_height() * scale <= d.y;
        fits.then(|| [x.clamp(lo, hi), d.y])
    }

    fn tree_position(&self, x: f64, y: Option<f64>) -> Option<[f64; 2]> {
        let scale = self.tree_scale();
        let half = HALF * scale;
        let height = self.art_height() * scale;
        let top = self.tree.top_inset + height;
        let right = self.width - half;
        if half > right || self.floor < top || !x.is_finite() {
            return None;
        }
        let [lo, hi] = self.tree_limits();
        let x = x.clamp(lo, hi);
        let bottom = y.unwrap_or(self.floor).clamp(top, self.floor);
        let [to_left, to_right] = self.tree_reach();
        let bounds = Rect::new(x - to_left, bottom - height, to_left + to_right, height);
        let Some(d) = self.last_dock.filter(|d| d.intersects(&bounds)) else {
            return Some([x, bottom]);
        };

        // Prefer a support when sliding. A floating tree can clear any Dock edge.
        let candidate = |lo: f64, hi: f64, base: f64| {
            (lo <= hi && (top..=self.floor).contains(&base)).then(|| [x.clamp(lo, hi), base])
        };
        // In a gap too narrow for all its boxes it stands against the Dock.
        let (before, after) = (d.x - to_right, d.x + d.width + to_left);
        let left = candidate(lo.min(before).max(half), before, bottom);
        let beside = candidate(after, hi.max(after).min(right), bottom);
        let on_dock = self.tree_on_dock(x);
        if y.is_none()
            && let Some(base) = [left, beside, on_dock]
                .into_iter()
                .flatten()
                .min_by(|a, b| (a[0] - x).abs().total_cmp(&(b[0] - x).abs()))
        {
            return Some(base);
        }
        // It only hangs over the ends of a Dock too short for it where there is no room beside.
        let room = shelf(Some(d), self.floor).and(left.or(beside));
        let above = on_dock.or_else(|| candidate(lo, hi, d.y).filter(|_| room.is_none()));
        let below = candidate(lo, hi, d.y + d.height + height);
        let distance = |[cx, cy]: [f64; 2]| (cx - x).abs() + (cy - bottom).abs();
        [left, beside, above, below]
            .into_iter()
            .flatten()
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
    }

    /// A stable, narrow strip for the shared hit panel. Each entry is the half-width of the
    /// solid centre of tree.svg for four points, top down. Leave gaps between tips clickable.
    pub fn tree_hit(&self, at: [f64; 2]) -> Option<Rect> {
        self.tree_grip(at).map(|(band, _)| band)
    }

    // The solid middle spans many rows. A vertical approach can cross several in one frame.
    pub(super) fn tree_panel(&self, at: [f64; 2]) -> Option<Rect> {
        let [x, y] = self.tree_base()?;
        let s = self.tree_scale();
        [(24., 136., 32.), (16., 160., 32.), (10., 168., 0.)]
            .into_iter()
            .map(|(half, top, bottom)| {
                Rect::new(x - half * s, y - top * s, 2. * half * s, (top - bottom) * s)
            })
            .find(|r| r.contains(at))
    }

    fn tree_grip(&self, at: [f64; 2]) -> Option<(Rect, [f64; 2])> {
        const HALF_WIDTHS: [u8; 50] = [
            1, 3, 5, 7, 9, 10, 12, 14, 13, 17, // y = 0..40
            20, 16, 18, 20, 23, 22, 26, 31, 24, 26, // 40..80
            28, 28, 30, 35, 40, 29, 31, 34, 33, 36, // 80..120
            42, 48, 40, 42, 39, 42, 43, 48, 54, 60, // 120..160
            47, 31, 11, 11, 11, 11, 11, 11, 11, 10, // 160..200
        ];
        let [x, bottom] = self.tree_base().filter(|_| !self.unseen.tree)?;
        let scale = self.tree_scale();
        // Use the same screen coordinate for each shared edge. Fractional scales can
        // otherwise leave a dead row when the pointer falls exactly between two bands.
        let edge = |i: usize| bottom - (HEIGHT - i as f64 * 4.0) * scale;
        if !(edge(0)..bottom).contains(&at[1]) {
            return None;
        }
        let nearest = ((at[1] - edge(0)) / (4.0 * scale)).round() as usize;
        let row = if at[1] < edge(nearest) {
            nearest - 1
        } else {
            nearest
        };
        let half = f64::from(*HALF_WIDTHS.get(row)?) * scale;
        let band = Rect::new(x - half, edge(row), 2.0 * half, edge(row + 1) - edge(row));
        band.contains(at).then_some((band, [x, bottom]))
    }

    pub(super) fn grab_tree(&mut self, at: [f64; 2]) -> bool {
        let Some((_, [x, y])) = self.tree_grip(at) else {
            return false;
        };
        self.hold = Some(Hold::Tree(Drag {
            offset: [x - at[0], y - at[1]],
            start_support: self.tree.saved_y.is_none().then_some(y),
            target: None,
        }));
        true
    }

    pub(super) fn drag_tree(&mut self, at: [f64; 2]) {
        let shown = self.tree_base();
        let Some(Hold::Tree(drag)) = &mut self.hold else {
            return;
        };
        if drag.target.is_none() {
            // It was grabbed where it was shown.
            self.tree.motion = Motion::at_rest();
        }
        let was = drag.target.or(shown);
        drag.move_to(at);
        let by_hand = was.zip(drag.target).map_or([0.0; 2], |(from, to)| {
            std::array::from_fn(|i| (to[i] - from[i]).abs() + SNAP)
        });
        self.tree_moved(shown, by_hand);
        self.tree.motion.by_hand = !self.tree.motion.is_over();
    }

    pub(super) fn release_tree(&mut self, drag: Drag) {
        let base = self.dragged_base(&drag);
        let Some([x, y]) = base.filter(|_| base != self.tree_place()) else {
            return;
        };
        let shown = self.tree.motion.shown([x, y]);
        // It floats where it was let go, but doesn't hang at the end of a Dock at the bottom.
        let [left, right] = self.tree_reach();
        let hangs = shelf(self.last_dock, self.floor).is_some_and(|d| {
            y + SNAP > d.y && x + right + SNAP > d.x && x - left - SNAP < d.x + d.width
        });
        let floats = !hangs && self.tree_position(x, None) != Some([x, y]);
        self.tree.saved_x = Some(x);
        self.tree.saved_y = floats.then_some(y);
        self.tree.left_at = None;
        self.unsaved = true;
        self.tree_moved(Some(shown), [0.0; 2]);
        self.tree.motion.by_hand = !self.tree.motion.is_over();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::{Desks, GRAVITY, Objects, Saved, SnowballScope};

    const DT: f64 = 1.0 / 30.0;
    const SIZE: [f64; 2] = [800.0, 500.0];

    fn show(desk: &mut Desk) -> [f64; 2] {
        desk.set_tree(true, true);
        assert!(!desk.step_on_desktop(DT, None, &[]));
        // Long enough for a fall.
        assert!(!desk.step_on_desktop(1.0, None, &[]));
        desk.tree_base().unwrap()
    }

    /// Nothing of a tree on the Dock is past its flat part, and nothing of one beside it is
    /// behind it.
    #[track_caller]
    fn assert_stands(desk: &Desk) {
        let [x, y] = desk.tree_place().unwrap();
        let d = desk.last_dock.unwrap();
        let scale = desk.tree_scale();
        let half = HALF * scale;
        assert!((half..=desk.width - half).contains(&x));
        let [left, right] = desk.tree.foot.map(|v| v * scale);
        let ends = [d.x, d.x + d.width];
        if y == d.y {
            let flat = [ends[0] + d.height / 4.0, ends[1] - d.height / 4.0];
            assert!(x - left >= flat[0] - 1e-9 && x + right <= flat[1] + 1e-9);
        } else {
            assert_eq!(y, desk.floor);
            assert!(x + half.max(right) <= ends[0] || x - half.max(left) >= ends[1]);
        }
    }

    fn boxes(x: &[f32]) -> Vec<TreeGift> {
        x.iter().map(|&x| TreeGift { style: 3, x }).collect()
    }

    #[test]
    fn a_tree_and_its_boxes_stand_on_the_dock_or_beside_it() {
        let dock = Rect::new(300.0, 520.0, 600.0, 80.0);
        for gifts in [
            TreeGifts::default().items().to_vec(),
            boxes(&[]),
            boxes(&[-12.0]),
            boxes(&[142.0, 60.0]),
        ] {
            for scale in [0.6, 1.0, 1.5] {
                let mut desk = Desk::new(1200.0, 600.0, &[]);
                desk.set_tree_gifts(&gifts);
                desk.set_tree_layout(scale, 24.0);
                let [x, y] = show(&mut desk);
                desk.step_on_desktop(DT, Some(dock), &[]);
                let mut on = 0;
                for lift in [0.0, 80.0, 86.0] {
                    assert!(desk.grab([x, y - 10.0], 0.0));
                    desk.drag([x, y - 100.0], 0.0);
                    for to in (0..=1200).step_by(3).map(f64::from) {
                        desk.drag([to, y - lift - 10.0], 0.1);
                        // One held beside the Dock at its height follows the pointer.
                        if lift == 0.0 || (dock.x..=dock.x + dock.width).contains(&to) {
                            assert_stands(&desk);
                        }
                        on += usize::from(desk.tree_place().unwrap()[1] == dock.y);
                    }
                    desk.drag([x, y - 10.0], 0.2);
                    desk.release(0.2);
                    desk.step_on_desktop(1.0, Some(dock), &[]);
                    assert_eq!(desk.tree_base(), Some([x, y]));
                }
                assert!(on > 300, "{on}");
            }
        }
    }

    #[test]
    fn the_sides_of_the_screen_stop_the_outermost_box() {
        let drag_to = |desk: &mut Desk, x: f64, dock| {
            let [from, y] = desk.tree_base().unwrap();
            assert!(desk.grab([from, y - 10.0], 0.0));
            desk.drag([x, y - 10.0], 0.1);
            desk.release(0.2);
            desk.step_on_desktop(1.0, dock, &[]);
            desk.tree_base().unwrap()[0]
        };
        for (gift, to, stands) in [(-12.0, 0.0, 97.0), (142.0, 800.0, 703.0)] {
            let mut desk = Desk::new(800.0, 500.0, &[]);
            desk.set_tree_gifts(&boxes(&[gift]));
            show(&mut desk);
            assert_eq!(drag_to(&mut desk, to, None), stands);
        }
        // Beside the Dock there is room for the branches, but not for the whole box.
        let dock = Some(Rect::new(150.0, 420.0, 500.0, 80.0));
        let mut desk = Desk::new(800.0, 500.0, &[]);
        desk.set_tree_gifts(&boxes(&[-12.0]));
        show(&mut desk);
        assert_eq!(drag_to(&mut desk, 0.0, dock), 85.0);
        // Exactly as much room as they take, where the difference rounds to less.
        let mut desk = Desk::new(216.0, 384.0, &[]);
        desk.set_tree_layout(1.35, 0.0);
        desk.set_tree_gifts(&boxes(&[-9.0, 111.0]));
        show(&mut desk);
        // And on a screen narrower than the boxes stand apart, the branches stay on it.
        let mut desk = Desk::new(150.0, 500.0, &[]);
        desk.set_tree_gifts(&boxes(&[-12.0, 142.0]));
        show(&mut desk);
        assert_eq!(drag_to(&mut desk, 0.0, None), 65.0);
    }

    #[test]
    fn a_tree_let_go_over_the_end_of_the_dock_finds_a_place() {
        let dock = Rect::new(300.0, 520.0, 600.0, 80.0);
        for (at, stands) in [
            ([895.0, 517.0], [816.0, 520.0]),
            ([905.0, 517.0], [965.0, 600.0]),
            ([305.0, 517.0], [383.0, 520.0]),
            ([295.0, 517.0], [235.0, 600.0]),
            ([970.0, 550.0], [970.0, 600.0]),
            // Higher or farther out it floats.
            ([905.0, 510.0], [905.0, 510.0]),
            ([975.0, 550.0], [975.0, 550.0]),
        ] {
            let mut desk = Desk::new(1200.0, 600.0, &[]);
            let [x, y] = show(&mut desk);
            desk.step_on_desktop(DT, Some(dock), &[]);
            assert!(desk.grab([x, y - 10.0], 0.0));
            // The Dock takes hold of a trunk over it. Until then the tree follows the pointer.
            desk.drag([at[0], at[1] - 90.0], 0.1);
            desk.drag([at[0], at[1] - 10.0], 0.2);
            let held = desk.tree_base().unwrap();
            assert_eq!(held[0], at[0]);
            desk.release(0.2);
            assert_eq!(desk.tree_base(), Some(held));
            assert!(desk.step_on_desktop(1.0, Some(dock), &[]));
            assert_eq!(desk.tree_base(), Some(stands));
            assert_eq!(desk.tree.saved_y.is_some(), stands == at);
        }
    }

    #[test]
    fn the_returning_dock_stops_a_fall_before_the_tree_sinks_below_the_screen() {
        let mut desk = Desk::new(800., 500., &[]);
        desk.tree.saved_x = Some(400.);
        desk.set_tree(true, true);
        desk.step_on_desktop(DT, Some(Rect::new(200., 359., 400., 141.)), &[]);
        for _ in 0..11 {
            desk.step_on_desktop(DT, None, &[]);
        }
        for _ in 0..30 {
            desk.step_on_desktop(DT, Some(Rect::new(200., 475., 400., 25.)), &[]);
            assert!(desk.tree_base().unwrap()[1] <= 500.);
        }
    }

    #[test]
    fn a_dock_that_leaves_lets_the_tree_fall_where_it_stood() {
        let dock = Rect::new(200.0, 420.0, 400.0, 80.0);
        // On the Dock, and pushed aside by its right end.
        for (at, stands) in [(400.0, [400.0, 420.0]), (640.0, [665.0, 500.0])] {
            let mut desk = Desk::new(800.0, 500.0, &[]);
            desk.tree.saved_x = Some(at);
            desk.set_tree(true, true);
            desk.step_on_desktop(DT, Some(dock), &[]);
            assert_eq!(desk.tree_base(), Some(stands));
            let (mut y, mut speed) = (stands[1], 0.0);
            while y < 500.0 {
                desk.step_on_desktop(DT, None, &[]);
                speed += GRAVITY * DT;
                y = (y + speed * DT).min(500.0);
                let [x, base] = desk.tree_base().unwrap();
                assert!(x == stands[0] && (base - y).abs() < 1e-9, "{base} {y}");
            }
            desk.step_on_desktop(DT, None, &[]);
            assert_eq!(desk.tree_base(), Some([stands[0], 500.0]));
            // Coming back up, the Dock lifts the tree from the floor.
            for y in [495.0, 460.0, 420.0] {
                desk.step_on_desktop(DT, Some(Rect { y, ..dock }), &[]);
                let base = if at == 400.0 { y } else { 500.0 };
                assert_eq!(desk.tree_base(), Some([stands[0], base]));
            }
            assert_eq!(desk.tree.saved_x, Some(at));
        }
    }

    #[test]
    fn a_tree_glides_to_a_new_place_and_keeps_up_with_the_dock_that_pushes_it() {
        // The Dock grows until there is no room left beside it, then shrinks again.
        let dock = |wide: f64| Rect::new(400.0 - wide / 2.0, 420.0, wide, 80.0);
        let mut desk = Desk::new(800.0, 500.0, &[]);
        desk.tree.saved_x = Some(70.0);
        desk.set_tree(true, false);
        desk.step_on_desktop(DT, Some(dock(500.0)), &[]);
        assert_eq!(desk.tree_base(), Some([70.0, 500.0]));
        let mut glides = 0;
        let mut moved = 0.0;
        let widths = (500..=700).chain((500..700).rev()).step_by(4);
        for wide in widths.map(f64::from) {
            let [before, _] = desk.tree_base().unwrap();
            let place = desk.tree_place().unwrap();
            desk.step_on_desktop(DT, Some(dock(wide)), &[]);
            let [x, _] = desk.tree_base().unwrap();
            assert_stands(&desk);
            glides += usize::from((desk.tree_place().unwrap()[0] - place[0]).abs() > 100.0);
            // It sets off gently, and never faster than the glide's own top speed.
            assert!((x - before - moved).abs() < 12.0 && (x - before).abs() < 30.0);
            moved = x - before;
        }
        assert_eq!(glides, 2);
        desk.step_on_desktop(1.0, Some(dock(500.0)), &[]);
        assert_eq!(desk.tree_base(), Some([70.0, 500.0]));

        // Pushed by the Dock's end, it never lags behind it.
        let mut desk = Desk::new(800.0, 500.0, &[]);
        desk.tree.saved_x = Some(160.0);
        desk.set_tree(true, false);
        for wide in (300..=480).step_by(30).map(f64::from) {
            desk.step_on_desktop(DT, Some(dock(wide)), &[]);
            assert_stands(&desk);
            assert_eq!(desk.tree_base(), desk.tree_place());
        }
        assert_eq!(desk.tree_base(), Some([95.0, 500.0]));
    }

    #[test]
    fn a_tree_makes_room_for_boxes_set_farther_out() {
        let dock = Rect::new(300.0, 420.0, 400.0, 80.0);
        let mut desk = Desk::new(1000.0, 500.0, &[]);
        desk.set_tree_gifts(&boxes(&[]));
        desk.tree.saved_x = Some(310.0);
        show(&mut desk);
        desk.step_on_desktop(1.0, Some(dock), &[]);
        assert_eq!(desk.tree_base(), Some([332.0, 420.0]));
        desk.set_tree_gifts(&boxes(&[5.0]));
        // It sets off from where it stands.
        assert_eq!(desk.tree_base(), Some([332.0, 420.0]));
        desk.step_on_desktop(1.0, Some(dock), &[]);
        assert_stands(&desk);
        assert_eq!(desk.tree_base(), Some([235.0, 500.0]));
    }

    #[test]
    fn only_initial_placement_looks_for_clear_space() {
        let stack = Saved {
            x: 270.0,
            radii: vec![30.0, 15.0],
        };
        let mut desk = Desk::new(800.0, 500.0, &[stack]);
        let mut window = Window {
            id: 1,
            frame: Rect::new(0.0, 40.0, 200.0, 460.0),
            seen: 0.0,
        };
        desk.set_tree(true, false);
        assert!(!desk.step_on_desktop(DT, None, &[window]));
        let [x, y] = desk.tree_base().unwrap();
        assert!(x - HALF >= 300.0);
        assert_eq!(y, 500.0);

        window.frame.x = x - HALF;
        desk.set_tree(true, true);
        assert!(!desk.step_on_desktop(DT, None, &[window]));
        assert_eq!(desk.tree_base(), Some([x, y]));
        assert_eq!(show(&mut desk), [x, y]);
    }

    #[test]
    fn only_foliage_and_trunk_catch_the_pointer() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let [x, y] = show(&mut desk);
        assert!((HALF..200.0).contains(&x));
        for (dx, dy) in [(0.0, 198.0), (-14.0, 160.0), (50.0, 42.0), (8.0, 6.0)] {
            let at = [x + dx, y - dy];
            let hit = desk.tree_hit(at).unwrap();
            assert!(hit.contains(at) && hit.height <= 8.0);
            assert!(desk.grab(at, 0.0));
            desk.release(0.1);
            assert!(!desk.step(DT));
        }
        for (dx, dy) in [
            (0.0, 208.0),
            (18.0, 190.0),
            (50.0, 100.0),
            (30.0, 11.0),
            (0.0, 0.0),
        ] {
            let at = [x + dx, y - dy];
            assert_eq!(desk.tree_hit(at), None);
            assert!(!desk.grab(at, 0.0));
        }
    }

    #[test]
    fn a_flank_follows_the_tips_of_the_branches() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        assert_eq!(desk.tree_flank(), None);
        show(&mut desk);
        for scale in [0.6, 1.0, 1.5] {
            desk.set_tree_layout(scale, 0.0);
            let flank = desk.tree_flank().unwrap();
            let [x, y] = flank.base;
            let [low, top] = flank.branches.map(|h| h / scale);
            assert_eq!(desk.tree_base(), Some([x, y]));
            for up in (low as i32 + 1..top as i32 - 20).step_by(3) {
                let up = f64::from(up) * scale;
                let half = flank.half - flank.slope * up;
                for side in [-1.0, 1.0] {
                    let hit = |out: f64| desk.tree_hit([x + side * (half + out * scale), y - up]);
                    assert!(hit(-1.0).is_some() && hit(16.0).is_none(), "{up}");
                }
            }
        }
    }

    #[test]
    fn size_and_hit_bands_scale_about_the_same_base() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let [x, y] = show(&mut desk);
        assert_eq!([x, y], [113.0, 500.0]);
        assert_eq!(desk.tree_scale(), 1.0);
        for (requested, scale) in [(0.2, 0.6), (1.25, 1.25), (2.0, 1.5), (f64::NAN, 1.0)] {
            desk.set_tree_layout(requested, 24.0);
            assert_eq!(desk.tree_scale(), scale);
            assert_eq!(desk.tree_base(), Some([x, y]));
            for (dx, dy) in [(0.0, 198.0), (50.0, 42.0), (-8.0, 6.0)] {
                let at = [x + dx * scale, y - dy * scale];
                let hit = desk.tree_hit(at).unwrap();
                assert!(hit.contains(at));
                assert!((hit.height - 4.0 * scale).abs() < 1e-9);
            }
            for dx in [-56.0, -26.0, 48.0] {
                let gift = [x + dx * scale, y - 12.0 * scale];
                assert!(desk.tree_hit(gift).is_none());
                assert!(!desk.grab(gift, 0.0));
            }
            assert!(desk.tree_hit([x + 20.0 * scale, y - 6.0 * scale]).is_none());
            assert!(desk.tree_hit([x, y - 202.0 * scale]).is_none());
        }
    }

    #[test]
    fn fractional_scales_leave_no_dead_rows_down_the_centre() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let [x, bottom] = show(&mut desk);
        for percent in (60..=150).step_by(5) {
            desk.set_tree_layout(f64::from(percent) / 100.0, 0.0);
            for half_points in 1..4 * percent {
                let at = [x, bottom - f64::from(half_points) / 2.0];
                assert!(
                    desk.tree_hit(at).is_some_and(|band| band.contains(at)),
                    "{percent}% at {at:?}"
                );
            }
            assert!(desk.tree_hit([x, bottom]).is_none());
        }
    }

    #[test]
    fn a_tight_fit_above_the_dock_never_loses_a_tree_to_rounding() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        desk.set_tree_layout(1.5, 24.0);
        let [x, _] = show(&mut desk);
        for available in 132..=328 {
            let y = 24.0 + f64::from(available);
            let dock = Rect::new(0.0, y, 800.0, 500.0 - y);
            assert!(!desk.step_on_desktop(DT, Some(dock), &[]));
            assert_eq!(desk.tree_base(), Some([x, y]));
            assert!((desk.tree_scale() * 219.0 - f64::from(available)).abs() < 1e-9);
        }
    }

    #[test]
    fn branch_drag_keeps_both_offsets_and_restores_the_drop_after_temporary_limits() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let [x, y] = show(&mut desk);
        desk.set_tree_layout(1.25, 24.0);
        assert!(desk.grab([x + 37.5, y - 100.0], 0.0));
        desk.drag([900.0, -50.0], 0.1);
        assert_eq!(
            desk.tree_base(),
            Some([800.0 - 1.25 * HALF, 24.0 + 1.25 * 219.0])
        );
        desk.drag([437.5, 250.0], 0.2);
        assert_eq!(desk.tree_base(), Some([400.0, 350.0]));
        assert!(!desk.step(DT));
        desk.release(0.2);
        assert!(desk.step(DT));
        assert_eq!(show(&mut desk), [400.0, 350.0]);

        desk.set_tree_layout(1.5, 36.0);
        assert_eq!(desk.tree_base(), Some([400.0, 364.5]));
        desk.set_tree(true, false);
        assert_eq!(desk.tree_base(), Some([400.0, 350.0]));
        desk.fit(350.0, 300.0);
        assert_eq!(desk.tree_scale(), 1.32);
        assert_eq!(desk.tree_base(), Some([350.0 - HALF * 1.32, 300.0]));
        desk.fit(800.0, 500.0);
        desk.set_tree_layout(1.25, 24.0);
        let dock = Rect::new(200.0, 330.0, 400.0, 170.0);
        assert!(!desk.step_on_desktop(DT, Some(dock), &[]));
        assert_eq!(desk.tree_base(), Some([400.0, 330.0]));
        assert_eq!(show(&mut desk), [400.0, 350.0]);
    }

    #[test]
    fn horizontal_sweeps_still_follow_the_floor_and_dock_in_both_directions() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let dock = Rect::new(200.0, 420.0, 400.0, 80.0);
        let [x, y] = show(&mut desk);
        assert!(!desk.step_on_desktop(DT, Some(dock), &[]));
        assert!(desk.grab([x + 30.0, y - 80.0], 0.0));
        for pointer in -10..=860 {
            desk.drag([f64::from(pointer), y - 83.0], 0.01);
            assert_stands(&desk);
        }
        desk.drag([430.0, y - 80.0], 0.02);
        desk.set_tree(true, true);
        assert!(desk.holding());
        assert!(!desk.step_on_desktop(1.0, Some(dock), &[]));
        assert_eq!(desk.tree_base(), Some([400.0, 420.0]));
        assert_eq!(desk.take_scoop(), None);
        assert_eq!(desk.take_dock_scoop(), None);
        desk.release(0.02);
        assert!(!desk.holding());
        assert!(desk.step_on_desktop(DT, Some(dock), &[]));
        assert!(!desk.step_on_desktop(DT, Some(dock), &[]));
        assert_eq!(desk.tree_base(), Some([400.0, 420.0]));
        assert_eq!(show(&mut desk), [400.0, 500.0]);
        assert!(!desk.step_on_desktop(DT, Some(dock), &[]));
        assert!(desk.grab([400.0, 410.0], 0.3));
        desk.drag([100.0, 408.0], 0.4);
        assert!(!desk.step_on_desktop(1.0, Some(dock), &[]));
        assert_eq!(desk.tree_base(), Some([100.0, 500.0]));
        desk.drag([100.0, 340.0], 0.5);
        desk.drag([100.0, 410.0], 0.6);
        assert!(!desk.step_on_desktop(1.0, Some(dock), &[]));
        assert_eq!(desk.tree_base(), Some([100.0, 420.0]));
        desk.drag([100.0, 490.0], 0.7);
        desk.release(0.7);
        assert!(desk.step(DT));
        assert_eq!(desk.tree_base(), Some([100.0, 500.0]));
    }

    #[test]
    fn a_trunk_drag_can_float_or_snap_near_either_surface() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let [x, y] = show(&mut desk);
        let dock = Rect::new(200.0, 420.0, 400.0, 80.0);
        assert!(!desk.step_on_desktop(DT, Some(dock), &[]));
        assert!(desk.grab([x - 6.0, y - 12.0], 0.0));
        for (target, expected) in [
            ([394.0, 388.0], [400.0, 400.0]),
            ([394.0, 404.0], [400.0, 420.0]),
            ([94.0, 476.0], [100.0, 488.0]),
            ([94.0, 484.0], [100.0, 500.0]),
            ([394.0, 338.0], [400.0, 350.0]),
        ] {
            desk.drag(target, 0.1);
            assert_eq!(desk.tree_base(), Some(expected));
        }
        desk.release(0.2);
        assert!(desk.step(DT));
        assert_eq!(show(&mut desk), [400.0, 350.0]);
    }

    #[test]
    fn side_docks_resolution_and_topper_clearance_are_temporary_constraints() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let [x, y] = show(&mut desk);
        let left = Some(Rect::new(0.0, 10.0, 90.0, 490.0));
        assert!(!desk.step_on_desktop(1.0, left, &[]));
        assert_eq!(desk.tree_base(), Some([155.0, y]));
        assert_eq!(show(&mut desk), [155.0, y]);
        assert!(desk.tree.saved_x.is_none() && x < 155.0);
        assert!(desk.grab([155.0, y - 10.0], 0.0));
        desk.drag([900.0, y], 0.5);
        desk.release(0.5);
        assert!(desk.step(DT));
        let right = Some(Rect::new(710.0, 10.0, 90.0, 490.0));
        assert!(!desk.step_on_desktop(1.0, right, &[]));
        assert_eq!(desk.tree_base(), Some([645.0, y]));

        desk.fit(130.0, 219.0);
        assert_eq!(show(&mut desk), [65.0, 219.0]);
        desk.fit(130.0, 218.0);
        assert_eq!(desk.tree_scale(), 218.0 / 219.0);
        assert!(desk.tree_hit([65.0, 200.0]).is_some());
        desk.set_tree(true, false);
        assert_eq!(desk.tree_scale(), 1.0);
        assert_eq!(desk.tree_base(), Some([65.0, 218.0]));
        desk.fit(129.0, 500.0);
        assert_eq!(desk.tree_scale(), 129.0 / 130.0);
        assert_eq!(desk.tree_base(), Some([64.5, 500.0]));
        desk.fit(77.0, 500.0);
        assert_eq!(desk.tree_base(), None);
        assert_eq!(desk.tree_hit([40.0, 490.0]), None);
        desk.fit(800.0, 500.0);
        assert_eq!(show(&mut desk), [735.0, 500.0]);
    }

    #[test]
    fn a_dock_that_leaves_no_room_cancels_the_drag_without_saving_it() {
        let mut desk = Desk::new(300.0, 290.0, &[]);
        let [x, y] = show(&mut desk);
        assert!(desk.grab([x, y - 10.0], 0.0));
        desk.drag([225.0, 100.0], 0.1);
        let dock = Some(Rect::new(10.0, 130.0, 280.0, 160.0));
        assert!(!desk.step_on_desktop(DT, dock, &[]));
        assert!(!desk.holding());
        assert_eq!(desk.tree_base(), None);
        desk.release(0.2);
        desk.set_tree(true, false);
        assert_eq!(desk.tree_scale(), 0.65);
        assert_eq!(desk.tree_base(), Some([x, 130.0]));
        assert_eq!(show(&mut desk), [x, y]);
    }

    #[test]
    fn balls_win_overlaps_and_hiding_cancels_only_a_tree_drag() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let [x, y] = show(&mut desk);
        desk.add(x);
        let at = [x, y - 8.0];
        assert!(desk.tree_hit(at).is_some() && desk.ball_at(at).is_some());
        assert!(desk.grab(at, 0.0));
        desk.set_tree(false, false);
        assert!(desk.holding());
        desk.drag([400.0, at[1]], 0.1);
        desk.release(0.2);
        assert!(desk.step(DT));
        assert_eq!(desk.balls().next().unwrap().x, 400.0);
        assert_eq!(show(&mut desk), [x, y]);

        assert!(desk.grab(at, 0.3));
        desk.drag([350.0, 100.0], 0.4);
        desk.set_tree(false, true);
        assert!(!desk.holding());
        assert_eq!(desk.tree_base(), None);
        assert_eq!(desk.tree_hit([350.0, at[1]]), None);
        desk.release(0.5);
        assert_eq!(show(&mut desk), [x, y]);
    }

    #[test]
    fn only_released_positions_survive_saves_hiding_and_clearing_snowballs() {
        let dir = std::env::temp_dir().join(format!("dw-tree-{}", std::process::id()));
        let settings = Some(dir.join("settings.json"));
        let path = dir.join("objects.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"screens":{"a":[{"x":600,"radii":[24,12]}]}}"#).unwrap();
        let mut desks = Desks::load(settings.clone());
        let legacy = Objects::load(&path);
        assert_eq!(legacy.screens["a"][0].radii, [24.0, 12.0]);
        for (key, target) in [("a", [370.5, 315.25]), ("b", [711.0, 500.0])] {
            desks.desk(key, SIZE, |desk| {
                let [x, y] = show(desk);
                assert!(desk.grab([x, y - 10.0], 0.0));
                desk.drag([target[0], target[1] - 10.0], 0.1);
            });
            let snapshot = desks.to_save().unwrap().1;
            assert!(!snapshot.tree_x.contains_key(key));
            assert!(!snapshot.tree_y.contains_key(key));
            assert_eq!(snapshot.screens, legacy.screens);
            desks.desk(key, SIZE, |desk| {
                desk.release(0.1);
                assert!(desk.step(DT));
                desk.set_tree(false, false);
            });
        }
        let saved = desks.to_save().unwrap().1;
        assert_eq!(saved.tree_x["a"], 370.5);
        assert_eq!(saved.tree_x["b"], 711.0);
        assert_eq!(saved.tree_y["a"], 315.25);
        assert!(!saved.tree_y.contains_key("b"));
        assert_eq!(saved.screens, legacy.screens);
        saved.save(&path).unwrap();

        let mut desks = Desks::load(settings);
        assert_eq!(desks.desk("a", SIZE, show), [370.5, 315.25]);
        desks.clear(SnowballScope::All);
        let cleared = desks.to_save().unwrap().1;
        assert!(cleared.screens.is_empty());
        assert_eq!(cleared.tree_x, saved.tree_x);
        assert_eq!(cleared.tree_y, saved.tree_y);
        assert_eq!(desks.desk("b", SIZE, show), [711.0, 500.0]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_x_alone_follows_the_surface_and_temporary_limits_never_rewrite_a_snapshot() {
        let mut desks = Desks {
            path: Some("objects.json".into()),
            kept: serde_json::from_str(r#"{"tree_x":{"a":400,"b":39},"tree_y":{"b":180}}"#)
                .unwrap(),
            ..Desks::default()
        };
        let kept = desks.kept.clone();
        desks.desk("a", SIZE, |desk| {
            assert_eq!(show(desk), [400.0, 500.0]);
            let dock = Rect::new(200.0, 420.0, 400.0, 80.0);
            assert!(!desk.step_on_desktop(DT, Some(dock), &[]));
            assert_eq!(desk.tree_base(), Some([400.0, 420.0]));
            assert_eq!(show(desk), [400.0, 500.0]);
        });
        desks.desk("b", SIZE, |desk| {
            desk.set_tree_layout(1.5, 30.0);
            assert_eq!(show(desk), [97.5, 358.5]);
            desk.set_tree_layout(0.6, 30.0);
            assert_eq!(show(desk), [39.0, 180.0]);
            assert!(desk.grab([39.0, 174.0], 0.0));
            desk.drag([390.0, 240.0], 0.1);
        });
        assert_eq!(desks.to_save().unwrap().1, kept);
    }

    #[test]
    fn reset_clears_live_and_disconnected_trees_without_disturbing_a_held_ball() {
        let mut desks = Desks {
            path: Some("objects.json".into()),
            kept: serde_json::from_str(
                r#"{
                "screens":{"b":[{"x":600,"radii":[20]}],"unseen":[{"x":300,"radii":[12,9]}]},
                "tree_x":{"a":400,"b":700,"unseen":400},
                "tree_y":{"a":320,"unseen":300}
            }"#,
            )
            .unwrap(),
            ..Desks::default()
        };
        let balls = desks.kept.screens.clone();
        desks.desk("a", SIZE, |desk| {
            desk.set_tree_layout(1.25, 26.0);
            assert_eq!(show(desk), [400.0, 320.0]);
            assert!(desk.grab([400.0, 310.0], 0.0));
            desk.drag([700.0, 340.0], 0.1);
        });
        desks.desk("b", SIZE, |desk| {
            assert_eq!(show(desk), [700.0, 500.0]);
            assert!(desk.grab([600.0, 480.0], 0.0));
        });
        desks.desk("auto", SIZE, |desk| {
            desk.set_tree(true, true);
            let window = Window {
                id: 1,
                frame: Rect::new(0.0, 0.0, 300.0, 500.0),
                seen: 0.0,
            };
            assert!(!desk.step_on_desktop(DT, None, &[window]));
            assert!(desk.tree_base().unwrap()[0] > 300.0);
        });
        desks.reset_tree_positions();
        desks.desk("a", SIZE, |desk| {
            assert!(!desk.holding());
            desk.release(0.2);
            assert!(desk.step(DT));
            assert_eq!(desk.tree_scale(), 1.25);
            assert_eq!(desk.tree_base(), Some([HALF * 1.25 + 48.0, 500.0]));
        });
        assert!(desks.desk("b", SIZE, |desk| desk.holding()));
        assert_eq!(desks.desk("auto", SIZE, show), [113.0, 500.0]);
        let saved = desks.to_save().unwrap().1;
        assert!(saved.tree_x.is_empty() && saved.tree_y.is_empty());
        assert_eq!(saved.screens, balls);
        assert_eq!(desks.desk("unseen", SIZE, show), [113.0, 500.0]);
    }

    #[test]
    fn malformed_tree_data_does_not_discard_other_positions_or_balls() {
        let mut data = serde_json::json!({"screens":{"a":[{"x":200,"radii":[8]}]}});
        for field in [
            serde_json::json!("bad"),
            serde_json::json!({"a":null,"b":250,"c":-1}),
        ] {
            data["tree_x"] = field.clone();
            data["tree_y"] = field.clone();
            let read: Objects = serde_json::from_value(data.clone()).unwrap();
            assert_eq!(read.screens["a"][0].x, 200.0);
            assert_eq!(read.tree_x.get("b").copied(), field["b"].as_f64());
            assert_eq!(read.tree_y, read.tree_x);
            assert!(!read.tree_x.contains_key("a") && !read.tree_x.contains_key("c"));
        }
    }
}
