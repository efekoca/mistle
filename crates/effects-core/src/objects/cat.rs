use super::{Desk, Hold, Rect};

/// Cursor travel in screen points before a press on the cat becomes a carry.
pub const CAT_DRAG_THRESHOLD: f64 = 4.0;
/// Cap the shared hit panel to a small square inside the head or body.
const MAX_HIT_HALF: f64 = 6.0;
const MIN_HIT_SIZE: f64 = 1.0;
/// Velocity window and stillness cutoff for the carried pendulum, in seconds.
const VEL_SPAN: f64 = 0.06;
const VEL_STILL: f64 = 0.05;
const VEL_MAX: f64 = 1500.0;
const OCCLUDERS: usize = 16;
pub const SNOW_BINS: usize = 16;

/// A single interactive region (head, chest, or hips) of the last presented cat pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatPart {
    pub center: [f64; 2],
    /// Semi-axes of the safe inscribed ellipse in screen points.
    pub axes: [f64; 2],
    /// World-space `[cos, sin]` rotation.
    pub rotation: [f64; 2],
}

impl CatPart {
    /// Fills the gap to `other`, no wider than the narrower of the two.
    pub fn joined(self, other: Self) -> Self {
        let [dx, dy] = [0, 1].map(|i| other.center[i] - self.center[i]);
        let apart = dx.hypot(dy);
        let r = self.axes[1].min(other.axes[1]);
        Self {
            center: [0, 1].map(|i| 0.5 * (self.center[i] + other.center[i])),
            axes: [0.5 * apart + r, r],
            rotation: if apart > 0.0 {
                [dx / apart, dy / apart]
            } else {
                [1.0, 0.0]
            },
        }
    }

    fn normalized(self, at: [f64; 2]) -> [f64; 2] {
        let dx = at[0] - self.center[0];
        let dy = at[1] - self.center[1];
        let [c, s] = self.rotation;
        [
            (c * dx + s * dy) / self.axes[0],
            (-s * dx + c * dy) / self.axes[1],
        ]
    }

    /// Small axis-aligned rectangle containing `at` whose four corners all stay inside the ellipse.
    fn inscribed_rect(self, at: [f64; 2]) -> Option<Rect> {
        let [rx, ry] = self.axes;
        if rx <= 0.0 || ry <= 0.0 || !at[0].is_finite() || !at[1].is_finite() {
            return None;
        }
        let [u0, v0] = self.normalized(at);
        let c0 = u0 * u0 + v0 * v0 - 1.0;
        if c0 >= 0.0 {
            return None;
        }
        let [c, s] = self.rotation;
        let ray = |dx: f64, dy: f64| -> f64 {
            let du = (c * dx + s * dy) / rx;
            let dv = (-s * dx + c * dy) / ry;
            let a = du * du + dv * dv;
            if a <= 0.0 {
                return 0.0;
            }
            let b = u0 * du + v0 * dv;
            ((-b + (b * b - a * c0).max(0.0).sqrt()) / a).max(0.0)
        };
        // By convexity of the ellipse, halving each cardinal reach guarantees all four corners lie inside.
        let left = (0.5 * ray(-1.0, 0.0)).min(MAX_HIT_HALF);
        let right = (0.5 * ray(1.0, 0.0)).min(MAX_HIT_HALF);
        let up = (0.5 * ray(0.0, -1.0)).min(MAX_HIT_HALF);
        let down = (0.5 * ray(0.0, 1.0)).min(MAX_HIT_HALF);
        let width = left + right;
        let height = up + down;
        (width >= MIN_HIT_SIZE && height >= MIN_HIT_SIZE)
            .then(|| Rect::new(at[0] - left, at[1] - up, width, height))
    }

    fn bounds(self) -> Rect {
        let [rx, ry] = self.axes;
        let [c, s] = self.rotation;
        let hx = (c * rx).hypot(s * ry);
        let hy = (s * rx).hypot(c * ry);
        Rect::new(self.center[0] - hx, self.center[1] - hy, 2.0 * hx, 2.0 * hy)
    }
}

/// Last presented cat hit geometry and its active occlusion masks, all inline (no allocations).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatTarget {
    /// Visual ground anchor `[x, y - lift]` so carrying starts without a vertical jump.
    pub anchor: [f64; 2],
    pub screen: [f64; 2],
    pub falling: bool,
    /// She is in the Cozy Box.
    pub boxed: bool,
    parts: [CatPart; 3],
    part_count: u8,
    bounds: Rect,
    occluders: [Rect; OCCLUDERS],
    occluder_count: u8,
    fully_occluded: bool,
    snow_x0: f64,
    snow_step: f64,
    snow_top: [f64; SNOW_BINS],
}

impl CatTarget {
    pub fn new(anchor: [f64; 2], screen: [f64; 2]) -> Self {
        let empty_part = CatPart {
            center: [0.0; 2],
            axes: [0.0; 2],
            rotation: [1.0, 0.0],
        };
        Self {
            anchor,
            screen,
            falling: false,
            boxed: false,
            parts: [empty_part; 3],
            part_count: 0,
            bounds: Rect::new(anchor[0], anchor[1], 0.0, 0.0),
            occluders: [Rect::new(0.0, 0.0, 0.0, 0.0); OCCLUDERS],
            occluder_count: 0,
            fully_occluded: false,
            snow_x0: 0.0,
            snow_step: 1.0,
            snow_top: [f64::INFINITY; SNOW_BINS],
        }
    }

    pub fn push_part(&mut self, part: CatPart) {
        let i = usize::from(self.part_count);
        if i >= self.parts.len() || part.axes[0] <= 0.0 || part.axes[1] <= 0.0 {
            return;
        }
        let b = part.bounds();
        if self.part_count == 0 {
            self.bounds = b;
        } else {
            let x0 = self.bounds.x.min(b.x);
            let y0 = self.bounds.y.min(b.y);
            let x1 = (self.bounds.x + self.bounds.width).max(b.x + b.width);
            let y1 = (self.bounds.y + self.bounds.height).max(b.y + b.height);
            self.bounds = Rect::new(x0, y0, x1 - x0, y1 - y0);
        }
        self.parts[i] = part;
        self.part_count += 1;
    }

    pub fn parts(&self) -> &[CatPart] {
        &self.parts[..usize::from(self.part_count)]
    }

    pub fn push_occluder(&mut self, rect: Rect) {
        if rect.width <= 0.0 || rect.height <= 0.0 || !rect.intersects(&self.bounds) {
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

    /// Re-verifies visibility at `at` and returns a small hit rectangle inside the head or body
    /// with windows, Dock, snow, transition, and drag-fade masks removed.
    pub fn hit_rect(&self, at: [f64; 2]) -> Option<Rect> {
        if self.fully_occluded
            || self.part_count == 0
            || !at[0].is_finite()
            || !at[1].is_finite()
            || at[0] < 0.0
            || at[0] >= self.screen[0]
            || at[1] < 0.0
            || at[1] >= self.screen[1]
        {
            return None;
        }
        let occluders = &self.occluders[..usize::from(self.occluder_count)];
        if occluders.iter().any(|r| r.contains(at)) {
            return None;
        }
        if at[1] >= self.snow_top_over(at[0], at[0]) {
            return None;
        }
        let parts = self.parts();
        // Curled up, the head lies on the chest and leaves a gap before the hips.
        let joint = match *parts {
            [_, chest, hips] => Some(chest.joined(hips)),
            _ => None,
        };
        let mut solid = parts.iter().chain(&joint);
        let rect = solid.find_map(|p| p.inscribed_rect(at))?;
        let mut x0 = rect.x.max(0.0);
        let mut y0 = rect.y.max(0.0);
        let mut x1 = (rect.x + rect.width).min(self.screen[0]);
        let mut y1 = (rect.y + rect.height).min(self.screen[1]);

        for occ in occluders {
            let ox0 = occ.x;
            let oy0 = occ.y;
            let ox1 = occ.x + occ.width;
            let oy1 = occ.y + occ.height;
            if x1 <= ox0 || x0 >= ox1 || y1 <= oy0 || y0 >= oy1 {
                continue;
            }
            let candidates = [
                (ox1 <= at[0]).then_some([ox1.max(x0), y0, x1, y1]),
                (ox0 >= at[0]).then_some([x0, y0, ox0.min(x1), y1]),
                (oy1 <= at[1]).then_some([x0, oy1.max(y0), x1, y1]),
                (oy0 >= at[1]).then_some([x0, y0, x1, oy0.min(y1)]),
            ];
            let best = candidates
                .into_iter()
                .flatten()
                .filter(|&[a, b, c, d]| c > a && d > b)
                .max_by(|a, b| {
                    ((a[2] - a[0]) * (a[3] - a[1])).total_cmp(&((b[2] - b[0]) * (b[3] - b[1])))
                })?;
            [x0, y0, x1, y1] = best;
        }
        y1 = y1.min(self.snow_top_over(x0, x1));
        if x0 > at[0] || at[0] >= x1 || y0 > at[1] || at[1] >= y1 {
            return None;
        }
        let width = x1 - x0;
        let height = y1 - y0;
        if width < MIN_HIT_SIZE || height < MIN_HIT_SIZE {
            return None;
        }
        Some(Rect::new(x0, y0, width, height))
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
            vx: self.velocity_x(now),
        })
    }
}

#[derive(Default)]
pub(super) struct Placement {
    target: Option<CatTarget>,
    pending: Option<CatCommand>,
}

impl Desk {
    pub fn set_cat(&mut self, target: Option<CatTarget>) {
        self.cat.target = target;
    }

    /// Whether something else is before the cat at `at`.
    pub(super) fn before_cat(&self, at: [f64; 2]) -> bool {
        self.under(at).is_some_and(|(i, _)| self.objects[i].near)
            || self.cat.target.is_some_and(|cat| cat.boxed) && self.behind_box(at)
    }

    pub fn cat_hit(&self, at: [f64; 2]) -> Option<Rect> {
        self.cat.target.as_ref()?.hit_rect(at)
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
            self.cat.target = None;
        }
    }

    pub fn take_cat_command(&mut self) -> Option<CatCommand> {
        self.cat.pending.take()
    }

    /// Cancels an active cat hold and clears the cat target without disturbing ball or tree drags.
    pub fn cancel_cat(&mut self) -> bool {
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
        if target.hit_rect(at).is_none() {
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
            self.cat.pending = Some(CatCommand::Drop {
                anchor: drag.anchor(),
            });
        } else if user {
            self.cat.pending = Some(CatCommand::Pet);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::{Desks, HitKind, NEW_RADIUS};
    use crate::{ObjectLayer, Window};

    fn sample_target(anchor: [f64; 2]) -> CatTarget {
        let mut target = CatTarget::new(anchor, [800.0, 500.0]);
        target.push_part(CatPart {
            center: [anchor[0], anchor[1] - 32.0],
            axes: [11.0, 10.0],
            rotation: [1.0, 0.0],
        });
        target.push_part(CatPart {
            center: [anchor[0] - 8.0, anchor[1] - 18.0],
            axes: [14.0, 11.0],
            rotation: [0.8, 0.6],
        });
        target
    }

    #[test]
    fn hit_rect_stays_small_inside_part_and_masks_occluders_and_snow() {
        let mut target = sample_target([300.0, 480.0]);
        let head = [300.0, 448.0];
        let rect = target.hit_rect(head).expect("head is clickable");
        assert!(rect.contains(head));
        assert!(rect.width <= 2.0 * MAX_HIT_HALF + 1e-6);
        assert!(rect.height <= 2.0 * MAX_HIT_HALF + 1e-6);
        assert!(target.hit_rect([360.0, 448.0]).is_none());

        // Snow covering the lower body blocks clicks below the crest while keeping the head open.
        target.set_snow(250.0, 100.0, [456.0; SNOW_BINS]);
        assert!(target.hit_rect([292.0, 462.0]).is_none());
        let above = target.hit_rect(head).expect("head above snow");
        assert!(above.y + above.height <= 456.0 + 1e-6);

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
    fn the_gap_between_chest_and_hips_can_be_clicked() {
        let part = |center, axes| CatPart {
            center,
            axes,
            rotation: [1.0, 0.0],
        };
        let chest = part([310.0, 465.0], [7.0, 6.0]);
        let mut target = CatTarget::new([300.0, 480.0], [800.0, 500.0]);
        target.push_part(part([322.0, 462.0], [9.0, 7.0]));
        target.push_part(chest);
        let middle = [300.0, 467.5];
        assert!(target.hit_rect(middle).is_none());

        target.push_part(part([290.0, 470.0], [8.0, 7.0]));
        assert!(target.hit_rect(middle).is_some());
        assert!(target.hit_rect([300.0, 460.0]).is_none());
        assert_eq!(chest.joined(chest).axes, [6.0, 6.0]);
    }

    #[test]
    fn priority_is_cat_then_ball_then_tree_and_cat_stays_behind_windows() {
        let mut desk = Desk::new(800.0, 500.0, &[]);
        desk.set_tree(true, true);
        desk.step_on_desktop(1.0 / 30.0, None, &[]);
        let [tx, ty] = desk.tree_base().unwrap();
        let at = [tx, ty - NEW_RADIUS];

        // Place cat target right over the same point as the tree and snowball.
        let mut cat = CatTarget::new([tx, ty], [800.0, 500.0]);
        cat.push_part(CatPart {
            center: at,
            axes: [14.0, 14.0],
            rotation: [1.0, 0.0],
        });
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
