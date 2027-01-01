//! A shared input window can be ready before a fast press, but must stay on the artwork.

use super::{Ball, Desk, GRIP, HitArea, HitKind, Rect};

impl Ball {
    fn grip_axes(self, front: bool) -> [f64; 2] {
        let extra = if front {
            ((24. - self.r) / 8.).clamp(0., GRIP)
        } else {
            GRIP
        };
        self.axes().map(|a| a + extra)
    }

    pub(super) fn panel(self, at: [f64; 2], front: bool) -> Option<Rect> {
        let [rx, ry] = self.grip_axes(front);
        let y = self.center_y();
        if !front && self.r <= super::NEW_RADIUS {
            let square = Rect::new(self.x - self.r, y - self.r, 2. * self.r, 2. * self.r);
            if square.contains(at) {
                return Some(square);
            }
        }
        let dx = ((at[0] - self.x) / rx).powi(2);
        let dy = ((at[1] - y) / ry).powi(2);
        if dx + dy >= 1. {
            return None;
        }
        // Keep the central panel still. Only reshape it at the rim.
        let half = if dx.max(dy) < 0.5 {
            0.5
        } else {
            (1. + dx - dy) * 0.5
        };
        let (w, h) = (rx * half.sqrt(), ry * (1. - half).sqrt());
        Some(Rect::new(self.x - w, y - h, 2. * w, 2. * h))
    }

    /// Systems with a shaped input region can cover the rim on all sides at once.
    pub fn grip_bands(self, front: bool) -> impl Iterator<Item = Rect> {
        let [rx, ry] = self.grip_axes(front);
        [0.2_f64, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4]
            .map(move |angle| {
                let (w, h) = (rx * angle.cos(), ry * angle.sin());
                Rect::new(self.x - w, self.center_y() - h, 2. * w, 2. * h)
            })
            .into_iter()
    }
}

impl Desk {
    /// Use the same visibility and drawing-order checks for a likely destination as for a hover.
    pub fn prepare_hit(
        &self,
        at: [f64; 2],
        previous: Option<[f64; 2]>,
        dock: Option<Rect>,
        hit: impl Fn([f64; 2]) -> Option<HitArea>,
    ) -> Option<HitArea> {
        let screen = Rect::new(0., 0., self.width, self.floor);
        if self.holding() || !screen.contains(at) || dock.is_some_and(|r| r.contains(at)) {
            return None;
        }
        let (point, mut area) = if let Some(area) = hit(at) {
            (at, area)
        } else {
            let next = self.approach(at, previous.filter(|&p| screen.contains(p))?)?;
            (next, hit(next)?)
        };
        if area.kind != HitKind::Cat && self.tree_hit(point) == Some(area.rect) {
            area.rect = self.tree_panel(point).unwrap_or(area.rect);
        }
        if let Some(d) = dock.filter(|d| area.rect.intersects(d)) {
            let r = &mut area.rect;
            if point[1] < d.y {
                r.height = d.y - r.y;
            } else if point[1] >= d.y + d.height {
                r.height -= d.y + d.height - r.y;
                r.y = d.y + d.height;
            } else if point[0] < d.x {
                r.width = d.x - r.x;
            } else {
                r.width -= d.x + d.width - r.x;
                r.x = d.x + d.width;
            }
        }
        Some(area)
    }

    fn approach(&self, at: [f64; 2], previous: [f64; 2]) -> Option<[f64; 2]> {
        let [dx, dy] = [0, 1].map(|i| at[i] - previous[i]);
        let step = dx * dx + dy * dy;
        if step < 1. {
            return None;
        }
        let mut nearest = None;
        let mut limit = 1.2_f64.min(100. / step.sqrt());
        let mut consider = |[x, y]: [f64; 2], radius: f64| {
            let t = ((x - at[0]) * dx + (y - at[1]) * dy) / step;
            if t > 0. && t <= limit && (at[0] + t * dx - x).hypot(at[1] + t * dy - y) <= radius {
                nearest = Some([x, y]);
                limit = t;
            }
        };
        if !self.unseen.balls {
            for b in self.balls() {
                consider([b.x, b.center_y()], b.r + GRIP);
            }
        }
        if let Some([x, y]) = self.cozy_box_base() {
            consider([x, y - 17. * self.cat_size], 32. * self.cat_size);
        }
        if let Some(chest) = self.cat_chest() {
            consider(chest, 20. * self.cat_size);
        }
        if let Some([x, y]) = self.tree_base() {
            let s = self.tree_scale();
            consider([x, y - 90. * s], 42. * s);
        }
        nearest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ObjectLayer,
        objects::{Saved, Unseen},
    };

    #[test]
    fn a_fast_approach_arms_the_middle_of_a_box_of_any_size() {
        for size in [0.8, 1., 1.95, 2.] {
            let mut desk = Desk::new(1000., 600., &[]);
            desk.set_cozy_box(true);
            desk.set_cat_size(size, &[]);
            desk.step_on_desktop(1., None, &[]);
            let [x, y] = desk.cozy_box_base().unwrap();
            let middle = y - 17. * size;
            let area = desk.prepare_hit([x, middle - 70.], Some([x, middle - 149.]), None, |at| {
                desk.hit_area(at, &[], None, ObjectLayer::Front, false)
            });
            assert!(area.unwrap().rect.contains([x, middle]), "{size}");
        }
    }

    #[test]
    fn a_fast_approach_arms_only_the_ball_and_a_turn_disarms_it() {
        let mut desk = Desk::new(
            800.,
            500.,
            &[Saved {
                x: 200.,
                radii: vec![8.],
            }],
        );
        for layer in [ObjectLayer::Front, ObjectLayer::Moving, ObjectLayer::Behind] {
            let panel = |p, last| {
                desk.prepare_hit(p, Some(last), None, |at| {
                    desk.hit_area(at, &[], None, layer, false)
                })
            };
            let near = [176., 492.];
            let area = panel(near, [136., 492.]).unwrap();
            assert!(!area.rect.contains(near));
            assert!(area.rect.contains([206., 498.]));
            assert_eq!(panel(near, [192., 492.]), None);
            assert_eq!(panel(near, near), None);
            assert_eq!(panel(near, [-1., 492.]), None);
            assert_eq!(panel([811., 492.], [761., 492.]), None);
        }
        assert!(desk.grab([206., 498.], 0.));
        desk.cancel_drag(1.);
        desk.set_unseen(Unseen {
            balls: true,
            ..Unseen::default()
        });
        assert!(
            desk.prepare_hit([176., 492.], Some([136., 492.]), None, |at| desk.hit_area(
                at,
                &[],
                None,
                ObjectLayer::Front,
                false
            ))
            .is_none()
        );
    }

    #[test]
    fn a_prepared_panel_obeys_the_presented_mask_and_dock() {
        let mut d = Desk::new(800., 500., &[]);
        let mut cat = super::super::cat::tests::target([400., 480.], [800., 500.], |x, y| {
            x.abs() < 18. && y < -8.
        });
        cat.push_occluder(Rect::new(406., 430., 20., 40.));
        d.set_cat(Some(cat));
        let dock = Rect::new(300., 465., 500., 35.);
        let aim = |at| {
            d.prepare_hit(at, Some([335., 460.]), Some(dock), |p| {
                d.hit_area(p, &[], Some(dock), ObjectLayer::Front, false)
            })
        };
        let area = aim([370., 460.]).unwrap();
        assert_eq!(area.kind, HitKind::Cat);
        assert!(area.rect.contains([392., 460.]));
        assert!(!area.rect.contains([406., 460.]));
        assert!(!area.rect.intersects(&dock));
        assert_eq!(aim([370., 470.]), None);
    }

    #[test]
    fn every_front_panel_corner_is_within_two_points_even_at_the_rim() {
        for r in [3., 8., 14., 24., 60.] {
            let b = Ball::new(100., r);
            for x in 0..=64 {
                for y in 0..=64 {
                    let at = [b.x + f64::from(x), b.center_y() + f64::from(y)];
                    if let Some(p) = b.panel(at, true) {
                        assert!(p.contains(at));
                        assert!(p.width.hypot(p.height) <= 2. * (r + 2.) + 1e-9);
                    }
                }
            }
            assert_eq!(
                b.panel([b.x + r + 0.5, b.center_y()], true).is_some(),
                r < 24.
            );
        }
    }

    #[test]
    fn a_vertical_sweep_can_press_deeper_in_the_tree_but_never_between_tips() {
        for scale in [0.6, 1., 1.5] {
            let mut d = Desk::new(800., 500., &[]);
            d.set_tree(true, false);
            d.set_tree_layout(scale, 0.);
            d.step(1.);
            let [x, y] = d.tree_base().unwrap();
            let panel = |p| {
                d.prepare_hit(p, None, None, |at| {
                    d.hit_area(at, &[], None, ObjectLayer::Front, false)
                })
                .unwrap()
                .rect
            };
            assert!(panel([x, y - 130. * scale]).contains([x + 10. * scale, y - 70. * scale]));
            for dx in [0., 15., 20.] {
                let p = panel([x + dx * scale, y - 100. * scale]);
                for i in 0..200 {
                    for side in [-1., 1.] {
                        let at = [
                            x + side * (p.width * 0.5 - 0.01),
                            y - (f64::from(i) + 0.5) * scale,
                        ];
                        assert!(!p.contains(at) || d.tree_hit(at).is_some());
                    }
                }
            }
        }
    }
}
