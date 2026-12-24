use super::{BTreeMap, Deserialize, Desk, Hold, Rect, Window, settle, shelf};

// assets/art/tree.svg is anchored at (65, 200). Only the trunk needs to stand on the Dock.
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

pub(super) struct Placement {
    enabled: bool,
    star: bool,
    scale: f64,
    top_inset: f64,
    initial_x: Option<f64>,
    // Only a completed drag belongs in a snapshot, including one triggered by another screen.
    pub(super) saved_x: Option<f64>,
    pub(super) saved_y: Option<f64>,
    /// Where a Dock that has left had pushed it to: it doesn't jump back.
    left_at: Option<f64>,
    /// How high it still is over its place, and how fast it falls, once the Dock is gone.
    drop: Option<[f64; 2]>,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            enabled: false,
            star: false,
            scale: 1.0,
            top_inset: 0.0,
            initial_x: None,
            saved_x: None,
            saved_y: None,
            left_at: None,
            drop: None,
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

fn fit(available: f64, length: f64) -> f64 {
    let scale = available / length;
    // Rounding the quotient up can make an exact fit fail a bounds check.
    if scale * length > available {
        scale * (1.0 - f64::EPSILON)
    } else {
        scale
    }
}

// Ignore a bad position without losing the balls or other screens' trees.
fn saved_positions<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
    minimum: f64,
) -> Result<BTreeMap<String, f64>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let mut positions = BTreeMap::new();
    if let Some(map) = value.as_object() {
        for (key, value) in map {
            if let Some(coord) = value.as_f64().filter(|&v| v >= minimum) {
                positions.insert(key.clone(), coord);
            }
        }
    }
    Ok(positions)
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

    pub(super) fn reset_tree_position(&mut self) {
        self.tree.initial_x = None;
        self.unsaved |= self.tree.saved_x.take().is_some();
        self.tree.saved_y = None;
        (self.tree.left_at, self.tree.drop) = (None, None);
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

    /// The Dock has changed under a tree that stood at `stood`: one that loses its support falls.
    pub(super) fn tree_after_dock(&mut self, stood: Option<[f64; 2]>) {
        let held = matches!(self.hold, Some(Hold::Tree(_)));
        let stood = stood.filter(|_| !held);
        self.tree.left_at = stood.filter(|_| self.last_dock.is_none()).map(|at| at[0]);
        let speed = self.tree.drop.take().map_or(0., |[_, speed]| speed);
        if let (Some(from), Some(to)) = (stood, self.tree_base()) {
            let falls = from[0] == to[0] && to[1] - from[1] > 0.01;
            self.tree.drop = falls.then_some([to[1] - from[1], speed]);
        }
    }

    pub(super) fn drop_tree(&mut self, dt: f64) {
        if let Some([height, speed]) = &mut self.tree.drop {
            *height = -settle(-*height, speed, 0., dt);
        }
        self.tree.drop = self.tree.drop.filter(|[height, _]| *height > 0.);
    }

    /// Bottom centre in screen points. Apply temporary constraints only to the displayed base.
    pub fn tree_base(&self) -> Option<[f64; 2]> {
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
        let [x, y] = self.tree_position(x, tree.saved_y)?;
        Some([x, y - tree.drop.map_or(0., |[height, _]| height)])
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
        if y >= self.floor - SNAP || drag.start_support.is_some() {
            return self.tree_position(x, None);
        }
        if let Some(d) = shelf(self.last_dock, self.floor)
            && y >= d.y - SNAP
            && x >= d.x
            && x <= d.x + d.width
        {
            return self.tree_position(x, None);
        }
        self.tree_position(x, Some(y))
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
        let x = x.clamp(half, right);
        let bottom = y.unwrap_or(self.floor).clamp(top, self.floor);
        let bounds = Rect::new(x - half, bottom - height, 2.0 * half, height);
        let Some(d) = self.last_dock.filter(|d| d.intersects(&bounds)) else {
            return Some([x, bottom]);
        };

        // Prefer a supported trunk when sliding. A floating tree can clear any Dock edge.
        let candidate = |lo: f64, hi: f64, base: f64| {
            (lo <= hi && (top..=self.floor).contains(&base)).then(|| [x.clamp(lo, hi), base])
        };
        let left = candidate(half, d.x - half, bottom);
        let beside = candidate(d.x + d.width + half, right, bottom);
        if y.is_none() {
            let trunk = TRUNK * scale;
            let on_dock = shelf(Some(d), self.floor).and_then(|d| {
                candidate(
                    (d.x + trunk).max(half),
                    (d.x + d.width - trunk).min(right),
                    d.y,
                )
            });
            if let Some(base) = [left, beside, on_dock]
                .into_iter()
                .flatten()
                .min_by(|a, b| (a[0] - x).abs().total_cmp(&(b[0] - x).abs()))
            {
                return Some(base);
            }
        }
        let above = candidate(half, right, d.y);
        let below = candidate(half, right, d.y + d.height + height);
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

    fn tree_grip(&self, at: [f64; 2]) -> Option<(Rect, [f64; 2])> {
        const HALF_WIDTHS: [u8; 50] = [
            1, 3, 5, 7, 9, 10, 12, 14, 13, 17, // y = 0..40
            20, 16, 18, 20, 23, 22, 26, 31, 24, 26, // 40..80
            28, 28, 30, 35, 40, 29, 31, 34, 33, 36, // 80..120
            42, 48, 40, 42, 39, 42, 43, 48, 54, 60, // 120..160
            47, 31, 11, 11, 11, 11, 11, 11, 11, 10, // 160..200
        ];
        let [x, bottom] = self.tree_base()?;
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
        self.tree.drop = None;
        self.hold = Some(Hold::Tree(Drag {
            offset: [x - at[0], y - at[1]],
            start_support: self.tree.saved_y.is_none().then_some(y),
            target: None,
        }));
        true
    }

    pub(super) fn release_tree(&mut self, drag: Drag) {
        if let Some([x, y]) = self.dragged_base(&drag)
            && Some([x, y]) != self.tree_base()
        {
            self.tree.saved_x = Some(x);
            self.tree.saved_y = (self.tree_position(x, None) != Some([x, y])).then_some(y);
            self.tree.left_at = None;
            self.unsaved = true;
        }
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
            let [x, y] = desk.tree_base().unwrap();
            assert!((HALF..=800.0 - HALF).contains(&x));
            if y == 500.0 {
                assert!(x + HALF <= dock.x || x - HALF >= dock.x + dock.width);
            } else {
                assert_eq!(y, dock.y);
                assert!(x - TRUNK >= dock.x && x + TRUNK <= dock.x + dock.width);
            }
        }
        desk.drag([430.0, y - 80.0], 0.02);
        desk.set_tree(true, true);
        assert!(desk.holding());
        assert!(!desk.step_on_desktop(DT, Some(dock), &[]));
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
        assert_eq!(desk.tree_base(), Some([100.0, 500.0]));
        desk.drag([100.0, 340.0], 0.5);
        desk.drag([100.0, 410.0], 0.6);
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
        assert!(!desk.step_on_desktop(DT, left, &[]));
        assert_eq!(desk.tree_base(), Some([155.0, y]));
        assert_eq!(show(&mut desk), [155.0, y]);
        assert!(desk.tree.saved_x.is_none() && x < 155.0);
        assert!(desk.grab([155.0, y - 10.0], 0.0));
        desk.drag([900.0, y], 0.5);
        desk.release(0.5);
        assert!(desk.step(DT));
        let right = Some(Rect::new(710.0, 10.0, 90.0, 490.0));
        assert!(!desk.step_on_desktop(DT, right, &[]));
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
