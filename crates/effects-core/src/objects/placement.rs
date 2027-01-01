use super::{BTreeMap, Deserialize, Desk, Rect, Window, settle};

// Ignore a bad position without losing other objects or screens.
pub(super) fn saved_positions<'de, D: serde::Deserializer<'de>>(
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

/// The distance still to travel to the new support, and the speed relative to it.
#[derive(Default)]
pub(super) struct Motion {
    by: [f64; 2],
    speed: [f64; 2],
    started: bool,
    pub(super) by_hand: bool,
}

impl Motion {
    pub(super) fn at_rest() -> Self {
        Self {
            started: true,
            ..Self::default()
        }
    }

    pub(super) fn is_over(&self) -> bool {
        self.by == [0.0; 2]
    }

    pub(super) fn following_hand(&self) -> bool {
        self.by_hand && !self.is_over()
    }

    pub(super) fn shown(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [x + self.by[0], y + self.by[1]]
    }

    /// Follow a moving edge by up to 'push'. Glide or fall the rest of the way.
    pub(super) fn moved(&mut self, from: Option<[f64; 2]>, to: Option<[f64; 2]>, push: [f64; 2]) {
        let Some((from, to)) = from.zip(to).filter(|_| self.started) else {
            *self = Self::default();
            return;
        };
        self.by_hand &= !self.is_over();
        for i in 0..2 {
            let (off, was) = (from[i] - to[i], self.by[i].abs());
            self.by[i] = if self.by_hand && was > 0.0 || off.abs() > was + push[i] {
                off
            } else {
                off.clamp(-was, was)
            };
            if self.by[i] == 0.0 {
                self.speed[i] = 0.0;
            }
        }
    }

    pub(super) fn step_around(
        &mut self,
        dt: f64,
        target: Option<[f64; 2]>,
        dock: Option<Rect>,
        reach: [f64; 2],
    ) {
        if self.by_hand
            && self.by[0] != 0.
            && let Some((to, d)) = target.zip(dock)
        {
            let from = self.shown(to);
            // Ease off before turning the corner or coming to rest on the far side.
            let remaining = if self.by[1] > 0. {
                self.by[1]
            } else {
                self.by[0].abs()
            };
            let limit = (18. * remaining).clamp(360., 960.);
            self.speed[0] = (self.speed[0].max(0.) + dt * 14000.).min(limit);
            // A fast sweep must not leave the object chasing the hand across the screen.
            let excess = self.by[0].abs() - reach[0] - reach[1];
            let travel = dt * self.speed[0].max(22. * excess);
            let next = if self.by[1] < 0. {
                // Retain the fall speed on release, but don't descend through the glass.
                let x = from[0] - self.by[0].clamp(-travel, travel);
                let clear = x + reach[1] <= d.x || x - reach[0] >= d.x + d.width;
                let base = if clear { to[1] } else { to[1].min(d.y) };
                [x, settle(from[1], &mut self.speed[1], base, dt)]
            } else {
                self.speed[1] = 0.;
                around(from, to, d, reach, travel)
            };
            self.by = [next[0] - to[0], next[1] - to[1]];
            if self.by[0] == 0. {
                self.speed[0] = 0.;
            }
            return;
        }
        self.step(dt);
    }

    pub(super) fn step(&mut self, dt: f64) {
        self.started = true;
        if self.is_over() {
            self.by_hand = false;
            return;
        }
        let [aside, below] = &mut self.by;
        let [across, down] = &mut self.speed;
        glide(aside, across, dt);
        if *below < 0.0 {
            *below = settle(*below, down, 0.0, dt);
        } else {
            // A support that returns mid-fall stops the descent.
            *down = down.min(0.);
            glide(below, down, dt);
        }
    }
}

/// Keep the foot on the clear side until it clears the top, in either direction.
pub(super) fn around(
    from: [f64; 2],
    to: [f64; 2],
    d: Rect,
    [left, right]: [f64; 2],
    travel: f64,
) -> [f64; 2] {
    let (low, high) = if from[1] > to[1] {
        (from, to)
    } else {
        (to, from)
    };
    let (before, after) = (d.x - right, d.x + d.width + left);
    let corner = if low[1] > d.y && low[0] <= before && high[0] > before {
        [before, d.y]
    } else if low[1] > d.y && low[0] >= after && high[0] < after {
        [after, d.y]
    } else {
        to
    };
    let distance = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let first = distance(from, corner);
    let total = first + distance(corner, to);
    if total < 0.15 || travel >= total {
        return to;
    }
    let (a, b, t) = if travel < first {
        (from, corner, travel / first)
    } else {
        (corner, to, (travel - first) / (total - first))
    };
    [0, 1].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// A flat contact patch fades into a one-to-one lift, without a step at its edge.
pub(super) fn near_surface(y: f64, base: f64, grip: f64, free: f64) -> f64 {
    let gap = base - y;
    if gap <= grip {
        return base;
    }
    if gap >= free {
        return y;
    }
    let t = (gap - grip) / (free - grip);
    base - t * t * (free + (free + grip) * (1. - t))
}

const PULL: f64 = 12.0;

fn glide(off: &mut f64, speed: &mut f64, dt: f64) {
    let pulled = (*speed + PULL * *off) * dt;
    let left = (-PULL * dt).exp();
    (*off, *speed) = ((*off + pulled) * left, (*speed - PULL * pulled) * left);
    if off.abs() < 0.1 && speed.abs() < 1.0 {
        (*off, *speed) = (0.0, 0.0);
    }
}

impl Desk {
    pub(super) fn blocked(
        &self,
        y: f64,
        height: f64,
        skip: Option<u64>,
        obstacle: Option<Rect>,
        windows: &[Window],
    ) -> Vec<(f64, f64)> {
        let mut blocked = Vec::new();
        for r in obstacle.iter().chain(windows.iter().map(|w| &w.frame)) {
            if r.y < y && r.y + r.height > y - height {
                blocked.push((r.x, r.x + r.width));
            }
        }
        for o in self.objects.iter().filter(|o| Some(o.id) != skip) {
            let (x, r) = (o.bottom().x, o.widest());
            blocked.push((x - r, x + r));
        }
        blocked
    }
}

/// Prefer separation but allow an exact fit on a crowded desktop.
pub(super) fn free_x(
    preferred: f64,
    [left, right]: [f64; 2],
    [before, after]: [f64; 2],
    mut blocked: Vec<(f64, f64)>,
) -> Option<f64> {
    blocked.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    for pad in [16.0, 0.0] {
        let mut start = left + pad + before;
        let mut best = None;
        for &(lo, hi) in blocked.iter().chain(&[(right, right)]) {
            let end = lo.min(right) - pad - after;
            if start <= end {
                let x = preferred.clamp(start, end);
                if best.is_none_or(|was: f64| (x - preferred).abs() < (was - preferred).abs()) {
                    best = Some(x);
                }
            }
            start = start.max(hi + pad + before);
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::Saved;
    const DT: f64 = 1. / 120.;
    const DOCK: Rect = Rect::new(420., 910., 670., 72.);

    #[test]
    fn a_level_sweep_climbs_and_descends_one_side_without_cutting_through_the_dock() {
        for (tree, width) in [(true, 65.), (false, 46.)] {
            let mut d = Desk::new(1512., 982., &[]);
            d.set_tree(tree, false);
            d.set_cozy_box(!tree);
            d.step_on_desktop(1., Some(DOCK), &[]);
            let base = |d: &Desk| d.tree_base().or_else(|| d.cozy_box_base()).unwrap();
            let [x, y] = base(&d);
            assert!(d.grab([x, y - 12.], 0.));
            d.drag([220., 970.], 0.5);
            d.step_on_desktop(1., Some(DOCK), &[]);
            let mut last = base(&d);
            for (i, x) in (220..=660).chain((220..660).rev()).enumerate() {
                d.drag([f64::from(x), 970.], 1. + i as f64 * DT);
                d.step_on_desktop(DT, Some(DOCK), &[]);
                let [a, b] = base(&d);
                assert!(
                    a + width <= DOCK.x + 1e-8 || b <= DOCK.y + 1e-8,
                    "tree={tree} {x}: {a} {b}"
                );
                assert!((a - last[0]).hypot(b - last[1]) < 10.);
                if x == 660 {
                    assert_eq!([a, b], [660., 910.]);
                }
                last = [a, b];
            }
            assert_eq!(last, [220., 982.]);
            d.release(12.);
            d.step_on_desktop(1., Some(DOCK), &[]);
            assert!(!d.following_hand());
        }
    }

    #[test]
    fn a_ball_let_go_while_it_turns_the_corner_ends_where_the_hand_left_it() {
        for frames in [0, 2, 5, 24] {
            let saved = Saved {
                x: 408.,
                radii: vec![12.],
            };
            let mut d = Desk::new(1512., 982., &[saved]);
            d.step_on_desktop(1., Some(DOCK), &[]);
            assert!(d.grab([408., 970.], 0.));
            d.drag([419., 970.], 0.1);
            d.drag([421., 970.], 0.1 + DT);
            for _ in 0..frames {
                d.step_on_desktop(DT, Some(DOCK), &[]);
            }
            d.release(1.);
            d.step_on_desktop(1., Some(DOCK), &[]);
            let b = d.balls().next().unwrap();
            assert_eq!(b.x, 421., "{frames}");
            assert!((b.y + b.r - DOCK.y).abs() < 1., "{frames}: {}", b.y);
        }
    }

    #[test]
    fn a_box_released_above_the_corner_slows_down_before_it_drops_past_the_glass() {
        let mut d = Desk::new(1512., 982., &[]);
        d.set_cozy_box(true);
        d.step_on_desktop(1., Some(DOCK), &[]);
        let [x, y] = d.cozy_box_base().unwrap();
        assert!(d.grab([x, y - 17.], 0.));
        d.drag([420., 843.], 0.5);
        d.release(0.6);
        let mut was = [420., 860.];
        for _ in 0..100 {
            d.step_on_desktop(DT, Some(DOCK), &[]);
            let [x, y] = d.cozy_box_base().unwrap();
            assert!(x >= 374. && x <= was[0] && y >= was[1]);
            assert!(x <= 374. || y <= DOCK.y);
            assert!((was[0] - x).hypot(y - was[1]) < 5.5, "{was:?} to {x}, {y}");
            was = [x, y];
        }
        assert_eq!(was, [374., 982.]);
        assert!(!d.following_hand());
    }

    #[test]
    fn easing_in_and_out_of_contact_is_continuous_and_free_travel_is_exact() {
        let mut d = Desk::new(1512., 982., &[]);
        d.set_tree(true, false);
        d.step(1.);
        let [x, y] = d.tree_base().unwrap();
        d.grab([x, y - 12.], 0.);
        let mut prev = y;
        for i in 1..=30 {
            d.drag([x, y - 12. - f64::from(i)], f64::from(i) * DT);
            let next = d.tree_base().unwrap()[1];
            assert!((0. ..3.).contains(&(prev - next)));
            prev = next;
        }
        assert_eq!(prev, y - 30.);
        d.release(1.);
        d.step(1.);
        assert_eq!(d.tree_base().unwrap()[1], prev);
        d.add(600.);
        assert!(d.grab([600., 974.], 2.));
        let mut was = 974.;
        for i in 1..=30 {
            d.drag([600., 974. - f64::from(i)], 2. + f64::from(i) * DT);
            let next = d.balls().next().unwrap().y;
            assert!((0. ..2.1).contains(&(was - next)));
            was = next;
        }
        assert_eq!(was, 944.);
    }

    #[test]
    fn a_ball_tracks_the_hand_at_the_floor_and_both_dock_corners() {
        for y in [970., 909.] {
            let mut d = Desk::new(
                1512.,
                982.,
                &[Saved {
                    x: 240.,
                    radii: vec![12.],
                }],
            );
            d.step_on_desktop(1., Some(DOCK), &[]);
            assert!(d.grab([240., 970.], 0.));
            d.drag([240., y], 0.2);
            let mut was = d.balls().next().unwrap();
            for x in 241..=1250 {
                d.drag([f64::from(x), y], 0.2 + f64::from(x - 240) * DT);
                d.step_on_desktop(DT, Some(DOCK), &[]);
                let b = d.balls().next().unwrap();
                let step = (b.x - was.x).hypot(b.y - was.y);
                assert!(step < if y == 909. { 2. } else { 10. }, "{x} {y} {step}");
                let dx = b.x - b.x.clamp(DOCK.x, DOCK.x + DOCK.width);
                assert!(dx.hypot((DOCK.y - b.y).max(0.)) >= b.r - 1e-6);
                was = b;
            }
            assert_eq!([was.x, was.y], [1250., y]);
        }
    }

    #[test]
    fn a_stationary_pointer_finishes_crossing_without_extending_the_throw_trail() {
        let mut d = Desk::new(
            1512.,
            982.,
            &[Saved {
                x: 408.,
                radii: vec![12.],
            }],
        );
        d.step_on_desktop(1., Some(DOCK), &[]);
        assert!(d.grab([408., 970.], 0.));
        d.drag([419., 970.], 0.1);
        d.drag([421., 970.], 0.1 + DT);
        assert_eq!(d.balls().next().unwrap().y, 970.);
        for _ in 0..24 {
            d.step_on_desktop(DT, Some(DOCK), &[]);
        }
        d.release(0.4);
        d.step_on_desktop(DT, Some(DOCK), &[]);
        let b = d.balls().next().unwrap();
        assert_eq!([b.x, b.y], [421., 898.]);
        assert!(!d.following_hand());
    }
}
