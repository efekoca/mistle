use super::{Ball, Desk, Flight, GRAVITY, Object, shelf};

fn gap(ball: Ball, top: Ball) -> f64 {
    top.center_y() - top.axes()[1] - (ball.y + ball.r)
}

impl Desk {
    /// Only guide a gentle placement. Do not redirect a throw or pick a new target mid-flight.
    pub(super) fn drop_target(&self, id: u64, [vx, vy]: [f64; 2]) -> Option<u64> {
        if vx.abs() > 90. || !(0. ..=180.).contains(&vy) {
            return None;
        }
        let held = self.objects.iter().find(|o| o.id == id)?;
        let ball = held.bottom();
        self.objects
            .iter()
            .filter_map(|base| {
                if base.id == id || !self.can_stack_on(base, held) {
                    return None;
                }
                let top = base.top();
                let dx = (top.x - ball.x).abs();
                let height = gap(ball, top);
                let reach = (ball.r + top.r + 6.).min(42.);
                (dx <= reach && (dx.max(10.)..=140.).contains(&height))
                    .then_some((base.id, dx.hypot(height)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    fn can_stack_on(&self, base: &Object, held: &Object) -> bool {
        let ball = held.bottom();
        let top = base.top();
        base.flight.is_none()
            && !self.holding_balls(base.id)
            && base.carries(held)
            && !shelf(self.last_dock, self.floor).is_some_and(|d| {
                top.y > d.y && ball.x.max(top.x) >= d.x && ball.x.min(top.x) < d.x + d.width
            })
    }

    pub(super) fn guide_drop(&self, i: usize, flight: &mut Flight, dt: f64) {
        let held = &self.objects[i];
        let Some(base) = self
            .objects
            .iter()
            .find(|o| Some(o.id) == flight.aim && self.can_stack_on(o, held))
        else {
            flight.aim = None;
            flight.vel[0] = 0.;
            return;
        };
        let (ball, top) = (held.bottom(), base.top());
        let height = gap(ball, top);
        let dx = top.x - ball.x;
        if dx.abs() > height.max(0.) + 2. {
            flight.aim = None;
            flight.vel[0] = 0.;
        } else if dt > 0. {
            // Remaining horizontal error is quadratic in the gap, so contact has no sideways kick.
            let down = (flight.vel[1] + 0.5 * GRAVITY * dt) * dt;
            let left = (1. - down / height.max(0.01)).max(0.);
            flight.vel[0] = dx * (1. - left * left) / dt;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::Saved;

    fn drop_at(x: f64, vx: f64, user: bool) -> Desk {
        let mut d = Desk::new(
            800.,
            500.,
            &[200., 500.].map(|x| Saved { x, radii: vec![8.] }),
        );
        assert!(d.grab([500., 492.], 0.));
        d.drag([x - 0.08 * vx, 414.], 0.22);
        d.drag([x, 414.], 0.3);
        if user {
            d.release(0.3);
        } else {
            d.cancel_drag(0.3);
        }
        d
    }

    #[test]
    fn a_near_drop_centres_during_the_fall_at_every_rate() {
        for hz in [15, 20, 30, 60, 120] {
            let dt = 1. / f64::from(hz);
            for vx in [0., 80.] {
                let mut d = drop_at(221., vx, true);
                let mut last = 221.;
                for _ in 0..hz {
                    d.step(dt);
                    let b = d.balls().last().unwrap();
                    assert!((200. ..=last).contains(&b.x));
                    assert!(last - b.x < 210. * dt);
                    if d.snowman_heads() != 0 {
                        assert!(last - b.x < 1. + 130. * dt);
                        break;
                    }
                    last = b.x;
                }
                assert_eq!(d.snowman_heads(), 2);
            }
        }
    }

    #[test]
    fn direction_distance_cancellation_and_a_missing_base_end_the_pull() {
        for (x, vx, user) in [(223., 0., true), (218., 150., true), (218., 0., false)] {
            let mut d = drop_at(x, vx, user);
            d.step(0.05);
            assert!((d.balls().last().unwrap().x - x - vx * 0.05).abs() < 1e-8);
        }
        let mut d = drop_at(218., 0., true);
        d.step(0.05);
        let x = d.balls().last().unwrap().x;
        assert!(x < 218.);
        assert!(d.grab([200., 492.], 0.4));
        d.drag([500., 492.], 0.5);
        d.step(0.05);
        assert_eq!(d.balls().next().unwrap().x, x);
    }
}
