use super::{Desk, Hold, Rect, Window};

/// Cursor travel in screen points before a press on the cat becomes a carry.
pub const CAT_DRAG_THRESHOLD: f64 = 4.0;
/// Cap the shared hit panel to a small square around the pointer.
const MAX_HIT_HALF: f64 = 11.0;
/// As much room around the fur as around a ball: a click just beside her is meant for her.
const SLACK: f64 = 2.;
/// Velocity window and stillness cutoff for the carried pendulum, in seconds.
const VEL_SPAN: f64 = 0.06;
const VEL_STILL: f64 = 0.05;
const VEL_MAX: f64 = 1500.0;
const OCCLUDERS: usize = 16;
pub const SNOW_BINS: usize = 16;

/// Points across and down the cat's picture.
pub const PICTURE: [usize; 2] = [112, 72];

/// Which points of the picture show the cat, and how the picture lies on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    /// A bit for each point, the left edge in the lowest one.
    pub rows: [u128; PICTURE[1]],
    pub corner: [f64; 2],
    /// One point to the right and one down in the picture.
    pub axes: [[f64; 2]; 2],
}

impl Outline {
    /// How many points on the screen one of the picture takes, squared.
    fn area(&self) -> f64 {
        let [x, y] = self.axes[0];
        x * x + y * y
    }

    fn covers(&self, at: [f64; 2]) -> bool {
        let from = [0, 1].map(|i| at[i] - self.corner[i]);
        let area = self.area();
        let [x, y] = self
            .axes
            .map(|axis| ((axis[0] * from[0] + axis[1] * from[1]) / area).floor());
        (0. ..PICTURE[0] as f64).contains(&x)
            && (0. ..PICTURE[1] as f64).contains(&y)
            && self.rows[y as usize] >> x as usize & 1 == 1
    }

    /// Takes in the points next to those it covers.
    fn grow(&mut self) {
        let wide = self.rows.map(|row| row | row << 1 | row >> 1);
        let last = wide.len() - 1;
        self.rows =
            std::array::from_fn(|y| wide[y.saturating_sub(1)] | wide[y] | wide[last.min(y + 1)]);
    }

    fn bounds(&self) -> Rect {
        let [right, down] = [0, 1].map(|i| self.axes[i].map(|n| n * PICTURE[i] as f64));
        let [x, y] = [0, 1].map(|i| self.corner[i] + right[i].min(0.) + down[i].min(0.));
        let [width, height] = [0, 1].map(|i| right[i].abs() + down[i].abs());
        Rect::new(x, y, width, height)
    }
}

/// The cat as last drawn and what hides parts of her, all inline (no allocations).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatTarget {
    /// Visual ground anchor `[x, y - lift]` so carrying starts without a vertical jump.
    pub anchor: [f64; 2],
    pub screen: [f64; 2],
    pub falling: bool,
    /// She is in the Cozy Box.
    pub boxed: bool,
    outline: Outline,
    occluders: [Rect; OCCLUDERS],
    occluder_count: u8,
    fully_occluded: bool,
    snow_x0: f64,
    snow_step: f64,
    snow_top: [f64; SNOW_BINS],
}

impl CatTarget {
    pub fn new(anchor: [f64; 2], screen: [f64; 2], mut outline: Outline) -> Self {
        for _ in 0..(SLACK / outline.area().sqrt()).round() as usize {
            outline.grow();
        }
        Self {
            anchor,
            screen,
            falling: false,
            boxed: false,
            outline,
            occluders: [Rect::new(0.0, 0.0, 0.0, 0.0); OCCLUDERS],
            occluder_count: 0,
            fully_occluded: false,
            snow_x0: 0.0,
            snow_step: 1.0,
            snow_top: [f64::INFINITY; SNOW_BINS],
        }
    }

    pub fn push_occluder(&mut self, rect: Rect) {
        if rect.width <= 0.0 || rect.height <= 0.0 || !rect.intersects(&self.outline.bounds()) {
            return;
        }
        let i = usize::from(self.occluder_count);
        if i < OCCLUDERS {
            self.occluders[i] = rect;
            self.occluder_count += 1;
        } else {
            // Fail closed when more occluders overlap the cat than our fixed buffer holds.
            self.fully_occluded = true;
        }
    }

    pub fn set_snow(&mut self, x0: f64, width: f64, tops: [f64; SNOW_BINS]) {
        self.snow_x0 = x0;
        self.snow_step = (width / SNOW_BINS as f64).max(1.0);
        self.snow_top = tops;
    }

    fn snow_top_over(&self, x0: f64, x1: f64) -> f64 {
        let bin = |x: f64| {
            (((x - self.snow_x0) / self.snow_step).floor() as isize)
                .clamp(0, SNOW_BINS as isize - 1) as usize
        };
        let lo = bin(x0);
        let hi = bin(x1);
        let mut top = f64::INFINITY;
        for &y in &self.snow_top[lo..=hi] {
            top = top.min(y);
        }
        top
    }

    /// Whether nothing but the cat shows between these edges.
    fn shows(&self, [left, top, right, bottom]: [f64; 4]) -> bool {
        let area = Rect::new(left, top, right - left, bottom - top);
        let steps =
            |from: f64, to: f64| (0..=(to - from).round() as usize).map(move |i| from + i as f64);
        left >= 0.
            && top >= 0.
            && right <= self.screen[0]
            && bottom <= self.screen[1].min(self.snow_top_over(left, right))
            && !self.occluders[..usize::from(self.occluder_count)]
                .iter()
                .any(|r| r.intersects(&area))
            && steps(top, bottom).all(|y| steps(left, right).all(|x| self.outline.covers([x, y])))
    }

    /// The whole outline as flat rectangles on whole points, for a system that wants to know where
    /// she takes clicks before the pointer gets there.
    pub fn bands(&self) -> Vec<Rect> {
        const TALL: i32 = 2;
        let whole = |from: f64, size: f64| from.floor() as i32..=(from + size).ceil() as i32;
        let bounds = self.outline.bounds();
        let mut bands = Vec::new();
        for top in whole(bounds.y, bounds.height).step_by(TALL as usize) {
            let covers = |x, y| self.outline.covers([x, y].map(f64::from));
            let mut left = None;
            for x in whole(bounds.x, bounds.width) {
                if (top..=top + TALL).all(|y| covers(x, y)) {
                    left.get_or_insert(x);
                } else if let Some(left) = left.take() {
                    let [x, y, width, height] = [left, top, x - 1 - left, TALL].map(f64::from);
                    bands.push(Rect::new(x, y, width, height));
                }
            }
        }
        bands
    }

    /// A small rectangle around `at`, on whole points, that shows nothing but the cat.
    pub fn hit_rect(&self, at: [f64; 2]) -> Option<Rect> {
        let [x, y] = at.map(f64::floor);
        let mut edges = [x, y, x + 1., y + 1.];
        if self.fully_occluded || !self.shows(edges) {
            return None;
        }
        let mut open = [true; 4];
        while open.contains(&true) {
            for side in 0..4 {
                if !open[side] {
                    continue;
                }
                let next = edges[side] + if side < 2 { -1. } else { 1. };
                let mut strip = edges;
                strip[side] = next;
                strip[(side + 2) % 4] = edges[side];
                open[side] = (next - at[side % 2]).abs() <= MAX_HIT_HALF && self.shows(strip);
                if open[side] {
                    edges[side] = next;
                }
            }
        }
        let [left, top, right, bottom] = edges;
        Some(Rect::new(left, top, right - left, bottom - top))
    }
}

/// Pointer-driven commands queued on `Desk` for `Cat` to consume on the next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CatCommand {
    Pet,
    PickUp,
    Drop { anchor: [f64; 2] },
}

/// Live carry target while the user is dragging the cat past the drag threshold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatCarry {
    pub anchor: [f64; 2],
    /// How far the hand is above where it took her.
    pub risen: f64,
    /// Horizontal cursor velocity in points per second; zero once the cursor stops.
    pub vx: f64,
}

pub(super) struct Drag {
    press_at: [f64; 2],
    cursor: [f64; 2],
    offset: [f64; 2],
    dragging: bool,
    trail: [(f64, [f64; 2]); 4],
    trail_len: usize,
}

impl Drag {
    fn new(at: [f64; 2], seen: f64, anchor: [f64; 2]) -> Self {
        let offset = [anchor[0] - at[0], anchor[1] - at[1]];
        let mut trail = [(0.0, [0.0; 2]); 4];
        trail[0] = (seen, at);
        Self {
            press_at: at,
            cursor: at,
            offset,
            dragging: false,
            trail,
            trail_len: 1,
        }
    }

    fn push_sample(&mut self, seen: f64, at: [f64; 2]) {
        if self.trail_len == self.trail.len() {
            self.trail.copy_within(1.., 0);
            self.trail_len -= 1;
        }
        self.trail[self.trail_len] = (seen, at);
        self.trail_len += 1;
        while self.trail_len > 2 && seen - self.trail[1].0 > VEL_SPAN {
            self.trail.copy_within(1..self.trail_len, 0);
            self.trail_len -= 1;
        }
    }

    /// Returns whether this motion just crossed the drag threshold.
    fn move_to(&mut self, at: [f64; 2], seen: f64) -> bool {
        if !at[0].is_finite() || !at[1].is_finite() {
            return false;
        }
        self.cursor = at;
        if !self.dragging {
            let moved = (at[0] - self.press_at[0]).hypot(at[1] - self.press_at[1]);
            if moved < CAT_DRAG_THRESHOLD {
                return false;
            }
            self.dragging = true;
            self.trail[0] = (seen, at);
            self.trail_len = 1;
            return true;
        }
        self.push_sample(seen, at);
        false
    }

    fn anchor(&self) -> [f64; 2] {
        [
            self.cursor[0] + self.offset[0],
            self.cursor[1] + self.offset[1],
        ]
    }

    fn velocity_x(&self, now: f64) -> f64 {
        if !self.dragging || self.trail_len < 2 {
            return 0.0;
        }
        let (t0, a) = self.trail[0];
        let (t1, b) = self.trail[self.trail_len - 1];
        if now - t1 > VEL_STILL || t1 <= t0 {
            return 0.0;
        }
        ((b[0] - a[0]) / (t1 - t0)).clamp(-VEL_MAX, VEL_MAX)
    }

    fn carry(&self, now: f64) -> Option<CatCarry> {
        self.dragging.then(|| CatCarry {
            anchor: self.anchor(),
            risen: self.press_at[1] - self.cursor[1],
            vx: self.velocity_x(now),
        })
    }
}

#[derive(Default)]
pub(super) struct Placement {
    target: Option<CatTarget>,
    pending: Option<CatCommand>,
    pub(super) dropped: bool,
    landing: bool,
}

impl Desk {
    pub fn set_cat(&mut self, target: Option<CatTarget>) {
        self.cat.dropped &= std::mem::take(&mut self.cat.landing);
        self.cat.target = target;
    }

    /// The last part of a drop still moves, but no longer accepts a catch.
    pub fn cat_landing(&mut self) {
        self.cat.landing = true;
    }

    /// Whether something else is before the cat at `at`.
    pub(super) fn before_cat(&self, at: [f64; 2]) -> bool {
        let boxed = self.cat.target.as_ref().is_some_and(|cat| cat.boxed);
        self.under(at)
            .is_some_and(|(i, _)| boxed || self.objects[i].near)
            || boxed && self.behind_box(at)
    }

    pub(super) fn cat_chest(&self) -> Option<[f64; 2]> {
        let [x, y] = self.cat.target.as_ref()?.anchor;
        Some([x, y - 20. * self.cat_size])
    }

    pub fn cat_size(&self) -> f64 {
        self.cat_size
    }

    /// The Cozy Box grows along with her.
    pub fn set_cat_size(&mut self, size: f64, windows: &[Window]) {
        if self.cat_size != size {
            let shown = self.cozy_box_base();
            self.cat_size = size;
            self.make_room_for_leaps(windows);
            self.box_after_dock(shown);
        }
    }

    pub fn cat_hit(&self, at: [f64; 2]) -> Option<Rect> {
        let target = self.cat.target.as_ref()?;
        target.hit_rect(at).filter(|_| !self.unseen.cat)
    }

    pub fn holding_cat(&self) -> bool {
        matches!(self.hold, Some(Hold::Cat(_)))
    }

    pub fn dragging_cat(&self) -> bool {
        matches!(self.hold, Some(Hold::Cat(ref d)) if d.dragging)
    }

    pub fn cat_carry(&self, now: f64) -> Option<CatCarry> {
        match &self.hold {
            Some(Hold::Cat(drag)) => drag.carry(now),
            _ => None,
        }
    }

    /// Consume a drag on contact so mouse-up cannot post a second drop or a pet.
    pub fn ground_cat(&mut self) {
        if self.dragging_cat() {
            self.hold = None;
            self.cat.pending = None;
            self.cat.dropped = true;
            self.cat.target = None;
        }
    }

    pub fn take_cat_command(&mut self) -> Option<CatCommand> {
        self.cat.pending.take()
    }

    /// Cancels an active cat hold and clears the cat target without disturbing ball or tree drags.
    pub fn cancel_cat(&mut self) -> bool {
        self.cat.dropped = false;
        self.cat.target = None;
        if self.cat.pending == Some(CatCommand::Pet) {
            self.cat.pending = None;
        }
        if !self.holding_cat() {
            return false;
        }
        self.cancel_drag(0.);
        true
    }

    pub(super) fn grab_cat(&mut self, at: [f64; 2], seen: f64) -> bool {
        let Some(target) = &self.cat.target else {
            return false;
        };
        if self.cat_hit(at).is_none() {
            return false;
        }
        let mut drag = Drag::new(at, seen, target.anchor);
        // Waiting for cursor travel can let the last airborne frame land under a stationary press.
        if target.falling {
            drag.dragging = true;
            self.cat.pending = Some(CatCommand::PickUp);
        }
        self.hold = Some(Hold::Cat(drag));
        true
    }

    pub(super) fn drag_cat(&mut self, at: [f64; 2], seen: f64) {
        let crossed = match &mut self.hold {
            Some(Hold::Cat(drag)) => drag.move_to(at, seen),
            _ => false,
        };
        if crossed {
            self.cat.pending = Some(CatCommand::PickUp);
        }
    }

    pub(super) fn finish_cat(&mut self, drag: Drag, user: bool) {
        if drag.dragging {
            self.cat.dropped = user;
            self.cat.pending = Some(CatCommand::Drop {
                anchor: drag.anchor(),
            });
        } else if user {
            self.cat.pending = Some(CatCommand::Pet);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::objects::{Desks, HitKind, NEW_RADIUS, Unseen};
    use crate::{ObjectLayer, Window};

    /// A cat that fills the points `shape` picks, seen from the ground under the picture.
    pub fn target(
        anchor: [f64; 2],
        screen: [f64; 2],
        shape: impl Fn(f64, f64) -> bool,
    ) -> CatTarget {
        CatTarget::new(anchor, screen, outline(anchor, shape))
    }

    fn outline(anchor: [f64; 2], shape: impl Fn(f64, f64) -> bool) -> Outline {
        let rows = std::array::from_fn(|y| {
            (0..PICTURE[0]).fold(0, |row, x| {
                row | u128::from(shape(x as f64 - 55.5, y as f64 - 54.5)) << x
            })
        });
        Outline {
            rows,
            corner: [anchor[0] - 56., anchor[1] - 55.],
            axes: [[1., 0.], [0., 1.]],
        }
    }

    #[test]
    fn what_could_not_be_drawn_takes_no_clicks() {
        let mut desk = Desk::new(1600., 500., &[]);
        desk.set_tree(true, false);
        desk.set_cozy_box(true);
        desk.step_on_desktop(1. / 30., None, &[]);
        desk.set_cat(Some(sample_target([400., 480.])));
        let [tree_x, tree_y] = desk.tree_base().unwrap();
        let [box_x, box_y] = desk.cozy_box_base().unwrap();
        // The ball lies before the cat.
        assert!(desk.add(600.));
        desk.objects[0].near = true;
        desk.set_cat(Some(sample_target([400., 480.])));
        let on = [
            [400., 448.],
            [tree_x, tree_y - 60.],
            [box_x + 10., box_y - 12.],
            [600., 490.],
        ];
        let taken = |desk: &mut Desk| {
            on.map(|at| {
                let hit = desk.hit_area(at, &[], None, ObjectLayer::Front, false);
                let taken = desk.grab(at, 0.);
                desk.cancel_drag(0.);
                assert_eq!(hit.is_some(), taken);
                taken
            })
        };
        assert_eq!(taken(&mut desk), [true; 4]);
        for (i, name) in ["cat", "tree", "box", "ball"].into_iter().enumerate() {
            desk.set_unseen(Unseen {
                cat: i == 0,
                tree: i == 1,
                cozy_box: i == 2,
                balls: i == 3,
            });
            let mut expected = [true; 4];
            expected[i] = false;
            assert_eq!(taken(&mut desk), expected, "{name}");
        }
        desk.set_unseen(Unseen::default());
        assert_eq!(taken(&mut desk), [true; 4]);
    }

    fn sample_target(anchor: [f64; 2]) -> CatTarget {
        target(anchor, [800., 500.], |x, y| {
            (x / 11.).hypot((y + 32.) / 10.) < 1. || ((x + 8.) / 14.).hypot((y + 18.) / 11.) < 1.
        })
    }

    #[test]
    fn hit_rect_stays_small_inside_the_cat_and_masks_occluders_and_snow() {
        let mut target = sample_target([300.0, 480.0]);
        let head = [300.0, 448.0];
        let rect = target.hit_rect(head).expect("head is clickable");
        assert!(rect.contains(head));
        assert!(rect.width <= 2.0 * MAX_HIT_HALF && rect.height <= 2.0 * MAX_HIT_HALF);
        assert!(target.hit_rect([360.0, 448.0]).is_none());
        assert!(target.hit_rect([f64::NAN, 448.0]).is_none());

        // Snow covering the lower body blocks clicks below the crest while keeping the head open.
        target.set_snow(250.0, 100.0, [456.0; SNOW_BINS]);
        assert!(target.hit_rect([292.0, 462.0]).is_none());
        let above = target.hit_rect(head).expect("head above snow");
        assert!(above.y + above.height <= 456.0);

        // An occluder covering the head blocks clicks there.
        target.push_occluder(Rect::new(280.0, 430.0, 40.0, 30.0));
        assert!(target.hit_rect(head).is_none());

        // Overflowing the fixed occluder buffer fails closed.
        let mut crowded = sample_target([300.0, 480.0]);
        for i in 0..=OCCLUDERS {
            crowded.push_occluder(Rect::new(285.0 + i as f64 * 0.5, 455.0, 4.0, 4.0));
        }
        assert!(crowded.hit_rect(head).is_none());
    }

    #[test]
    fn the_whole_cat_takes_a_click_mirrored_and_turned_too() {
        // A back, a thin tail and a gap between them.
        let shape = |x: f64, y: f64| {
            (x + 2.).hypot(y + 15.) < 12. || x < -16. && x > -40. && (y + 5.).abs() < 3.
        };
        let anchor = [300., 480.];
        let upright = outline(anchor, shape);
        for (mirror, angle) in [(1., 0f64), (-1., 0.), (1., 0.4), (-1., -0.7)] {
            let (sin, cos) = angle.sin_cos();
            let place = |x: f64, y: f64| {
                let x = x * mirror;
                [anchor[0] + cos * x - sin * y, anchor[1] + sin * x + cos * y]
            };
            let turned = Outline {
                corner: place(-56., -55.),
                axes: [[cos * mirror, sin * mirror], [-sin, cos]],
                ..upright
            };
            let cat = CatTarget::new(anchor, [800., 500.], turned);
            for (x, y) in (-55..56).flat_map(|x| (-54..17).map(move |y| (x, y))) {
                let [x, y] = [x, y].map(f64::from);
                let near = |r: i32| {
                    (-r..=r).any(|i| (-r..=r).any(|j| shape(x + f64::from(i), y + f64::from(j))))
                };
                let hit = cat.hit_rect(place(x, y));
                if shape(x, y) {
                    let rect = hit.unwrap_or_else(|| panic!("{x} {y} at {angle}"));
                    assert!(rect.contains(place(x, y)));
                }
                assert!(hit.is_none() || near(4), "{x} {y} at {angle}");
            }
        }
    }

    #[test]
    fn a_click_on_the_very_edge_of_the_cat_is_for_her() {
        // The top of a back, as while she lies down under a resting pointer.
        let cat = target([300., 480.], [800., 500.], |x, y| x.abs() < 20. && y > -18.);
        let edge = 480. - 18.;
        for (out, there) in [(-0.4, true), (0.1, true), (1.4, true), (3.1, false)] {
            for x in [292., 292.07, 292.5, 292.93] {
                let hit = cat.hit_rect([x, edge - out]);
                assert_eq!(hit.is_some(), there, "{x} {out}");
                if let Some(r) = hit {
                    assert!(r.contains([x, edge - out]));
                    assert!(
                        [r.x, r.y, r.width, r.height]
                            .iter()
                            .all(|n| n.fract() == 0.)
                    );
                }
            }
        }
    }

    #[test]
    fn priority_is_cat_then_ball_then_tree_and_cat_stays_behind_windows() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        desk.set_tree(true, true);
        desk.step_on_desktop(1.0 / 30.0, None, &[]);
        let [tx, ty] = desk.tree_base().unwrap();
        let at = [tx, ty - NEW_RADIUS];

        // Place cat target right over the same point as the tree and snowball.
        let cat = target([tx, ty], [800., 500.], |x, y| x.hypot(y + NEW_RADIUS) < 14.);
        assert!(desk.add(tx));
        let kind = |desk: &Desk| {
            desk.hit_area(at, &[], None, ObjectLayer::Behind, false)
                .unwrap()
                .kind
        };

        // The cat stands in front of both.
        desk.set_cat(Some(cat));
        assert_eq!(kind(&desk), HitKind::Cat);
        assert!(desk.grab(at, 1.0));
        assert!(desk.holding_cat());
        desk.cancel_cat();

        // Without her the ball wins over the tree.
        assert_eq!(kind(&desk), HitKind::Object { front: false });
        assert!(desk.grab(at, 2.0));
        assert!(desk.holding_ball());
        desk.release(2.1);
        desk.objects.clear();
        let over_tree = desk
            .hit_area(at, &[], None, ObjectLayer::Behind, false)
            .unwrap();
        assert_eq!(over_tree.kind, HitKind::Object { front: false });
        assert_eq!(Some(over_tree.rect), desk.tree_hit(at));
        assert!(desk.grab(at, 3.0));
        assert!(desk.dragging_tree());
        desk.release(3.1);
        desk.set_tree(false, false);
        desk.set_cat(Some(cat));

        // Even with ObjectLayer::Front, a window covering the cat masks it, and a drag fade masks it.
        let win = [Window {
            id: 1,
            frame: Rect::new(tx - 30.0, at[1] - 30.0, 60.0, 60.0),
            seen: 0.0,
        }];
        assert!(
            desk.hit_area(at, &win, None, ObjectLayer::Front, false)
                .is_none()
        );
        assert!(
            desk.hit_area(at, &[], None, ObjectLayer::Front, true)
                .is_none()
        );
        assert!(
            desk.hit_area(at, &[], Some(win[0].frame), ObjectLayer::Front, false)
                .is_none()
        );
        let front_uncovered = desk
            .hit_area(at, &[], None, ObjectLayer::Front, false)
            .unwrap();
        assert_eq!(front_uncovered.kind, HitKind::Cat);

        // Re-verify on grab: moving the target away before click prevents grabbing.
        desk.set_cat(Some(sample_target([100.0, 480.0])));
        assert!(!desk.grab(at, 4.0));
    }

    #[test]
    fn pet_drag_velocity_and_cancel_commands() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        let anchor = [300.0, 480.0];
        desk.set_cat(Some(sample_target(anchor)));
        let head = [300.0, 448.0];

        // Short press below threshold pets the cat.
        assert!(desk.grab(head, 1.0));
        assert!(desk.holding());
        assert!(desk.holding_cat());
        assert!(!desk.holding_ball());
        assert!(!desk.dragging_cat());
        desk.drag([head[0] + CAT_DRAG_THRESHOLD * 0.5, head[1]], 1.02);
        assert!(!desk.dragging_cat());
        assert_eq!(desk.take_cat_command(), None);
        desk.release(1.05);
        assert!(!desk.holding());
        assert_eq!(desk.take_cat_command(), Some(CatCommand::Pet));

        // Crossing threshold emits PickUp, tracks offset + velocity, decays on stillness, and drops.
        assert!(desk.grab(head, 2.0));
        desk.drag([head[0] + 10.0, head[1] - 20.0], 2.02);
        assert!(desk.dragging_cat());
        assert_eq!(desk.take_cat_command(), Some(CatCommand::PickUp));
        desk.drag([head[0] + 40.0, head[1] - 20.0], 2.05);
        let carry = desk.cat_carry(2.06).expect("carrying");
        assert!((carry.anchor[0] - (anchor[0] + 40.0)).abs() < 1e-6);
        assert!((carry.anchor[1] - (anchor[1] - 20.0)).abs() < 1e-6);
        assert!(carry.vx > 500.0);
        assert_eq!(desk.cat_carry(2.20).unwrap().vx, 0.0);
        desk.release(2.21);
        assert_eq!(
            desk.take_cat_command(),
            Some(CatCommand::Drop {
                anchor: [anchor[0] + 40.0, anchor[1] - 20.]
            })
        );

        // Cancelling a pending click (before drag threshold) emits neither Pet nor Drop and clears target.
        assert!(desk.grab(head, 3.0));
        desk.cancel_cat();
        assert!(!desk.holding_cat());
        assert!(desk.cat_hit(head).is_none());
        assert_eq!(desk.take_cat_command(), None);

        // Cancelling an active carry (pause / screen loss / resize) drops at current x.
        desk.set_cat(Some(sample_target(anchor)));
        assert!(desk.grab(head, 4.0));
        desk.drag([head[0] - 30.0, head[1] - 40.0], 4.02);
        let _ = desk.take_cat_command();
        desk.fit(900.0, 600.0);
        assert!(!desk.holding_cat());
        assert_eq!(
            desk.take_cat_command(),
            Some(CatCommand::Drop {
                anchor: [anchor[0] - 30.0, anchor[1] - 40.]
            })
        );

        // Desks::cancel_cat cancels matching key or all keys.
        let mut desks = Desks::default();
        desks.desk("a", [800.0, 500.0], |d| {
            d.set_cat(Some(sample_target(anchor)));
            assert!(d.grab(head, 5.0));
            d.drag([head[0] + 20.0, head[1] - 10.0], 5.02);
            let _ = d.take_cat_command();
        });
        desks.cancel_cat(Some("b"));
        assert!(desks.holding());
        desks.cancel_cat(Some("a"));
        assert!(!desks.holding());
        let cmds = desks.desk("a", [800.0, 500.0], |d| d.take_cat_command());
        assert_eq!(
            cmds,
            Some(CatCommand::Drop {
                anchor: [anchor[0] + 20.0, anchor[1] - 10.]
            })
        );
    }
}
