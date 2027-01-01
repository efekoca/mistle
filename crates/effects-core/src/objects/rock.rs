//! A ball the cat can't push away rocks in the hollow it lies in, and rolls back into it.
use super::*;
use crate::cat::strain;

/// The push of both paws on a ball of `LIGHT` radius, in points per second squared. A ball's mass
/// grows with the cube of its radius.
const PUSH: f64 = 430.;
const LIGHT: f64 = 16.;
/// The slope of the hollow, as a share of `GRAVITY` per radius the ball is out of it.
const SLOPE: f64 = 0.65;
/// The share of critical damping the snow gives.
const DAMPING: f64 = 0.28;
/// As a share of its radius, how far the ball gets before it is over the rim.
const RIM: f64 = 0.3;
/// The speed at which it leaves the paws.
const AWAY: f64 = 130.;
/// The ball is on its way before the paws have come this many milliseconds further after it.
const LEAD: f64 = 160.;
const STEP: f64 = 1. / 240.;
/// Points, and points per second, below which it lies still.
const STILL: f64 = 0.02;

pub(super) struct Rock {
    id: u64,
    home: f64,
    /// Where the ball was left. If it is elsewhere, something else has moved it.
    x: f64,
    vel: f64,
    /// Which way the cat pushes and how far into its clip it is.
    push: Option<(f64, f64)>,
}

impl Desk {
    /// Both paws are on ball `id` for the next step, `ms` into the cat's clip.
    pub fn shove(&mut self, id: u64, sign: f64, ms: f64) {
        let Some(o) = self.objects.iter().find(|o| o.id == id) else {
            return;
        };
        let x = o.bottom().x;
        let rock = self.rocking.take().filter(|r| r.id == id && r.x == x);
        self.rocking = Some(Rock {
            push: Some((sign, ms)),
            ..rock.unwrap_or(Rock {
                id,
                home: x,
                x,
                vel: 0.,
                push: None,
            })
        });
    }

    pub(super) fn rock(&mut self, dt: f64) {
        let Some(mut rock) = self.rocking.take() else {
            return;
        };
        let Some(i) = self.objects.iter().position(|o| {
            o.id == rock.id && o.flight.is_none() && self.loose(o) && o.bottom().x == rock.x
        }) else {
            return;
        };
        let id = rock.id;
        let push = rock.push.take();
        let b = self.objects[i].bottom();
        let [left, right] = [-1., 1.].map(|sign| {
            let ahead = self.ahead(i, sign).map(|(_, room)| room);
            sign * ahead
                .fold((self.wall(b, sign) - b.x) * sign - b.r, f64::min)
                .max(0.)
        });
        // A wall or another ball may have covered the hollow while the ball was away.
        rock.home = rock.home.clamp(b.x + left, b.x + right);
        let pull = SLOPE * GRAVITY / b.r;
        let light = LIGHT * self.cat_size;
        let steps = (dt / STEP).ceil().max(1.);
        let dt = dt / steps;
        let mut x = b.x;
        for k in 0..steps as u32 {
            let force = push.map_or(0., |(sign, ms)| {
                let at = ms + LEAD + 1000. * dt * (f64::from(k) + 0.5);
                sign * PUSH * (light / b.r).powi(3) * strain(at)
            });
            let out = x - rock.home;
            rock.vel += (force - pull * out - 2. * DAMPING * pull.sqrt() * rock.vel) * dt;
            let to = (x + rock.vel * dt).clamp(b.x + left, b.x + right);
            rock.vel = (to - x) / dt;
            x = to;
        }
        let out = x - rock.home;
        let base = b.y + b.r;
        let away = out.abs() > RIM * b.r
            || surface_at(shelf(self.last_dock, self.floor), self.floor, x) != base;
        let still = push.is_none() && out.abs() < STILL && rock.vel.abs() < STILL;
        if still {
            x = rock.home;
        }
        let object = &mut self.objects[i];
        object.balls[0].x = x;
        object.balls[0].spin += (x - b.x) / b.r;
        object.stack();
        if away {
            object.flight = Some(Flight {
                vel: [out.signum() * AWAY, 0.],
                rolling: true,
                touching_cat: true,
                ..Flight::default()
            });
        } else if !still {
            rock.x = x;
            self.rocking = Some(rock);
        }
        self.press(id, [b.x, x], b.r, base < self.floor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: f64 = 500.;

    fn desk(balls: &[(f64, f64)]) -> Desk {
        let saved: Vec<Saved> = balls
            .iter()
            .map(|&(x, r)| Saved { x, radii: vec![r] })
            .collect();
        Desk::new(1000., 500., &saved)
    }

    /// Pushes the first ball for a whole clip. Returns the furthest it got in each heave, and when
    /// it gave way.
    fn push(desk: &mut Desk, sign: f64, fps: f64) -> ([f64; 3], Option<f64>) {
        let mut peaks = [0f64; 3];
        let home = desk.objects[0].bottom().x;
        for ms in (0..(7.4 * fps) as u32).map(|i| f64::from(i) * 1000. / fps) {
            if ms < 5400. {
                desk.shove(0, sign, ms);
            }
            desk.step(1. / fps);
            if desk.objects[0].flight.is_some() {
                return (peaks, Some(ms));
            }
            let heave = usize::from(ms > 1650.) + usize::from(ms > 2450.);
            let out = (desk.objects[0].bottom().x - home) * sign;
            peaks[heave] = peaks[heave].max(out);
        }
        (peaks, None)
    }

    #[test]
    fn a_heavy_ball_gives_a_little_and_rolls_back_home() {
        let mut lighter = f64::INFINITY;
        for r in [20., 24., 34., 45., MAX_RADIUS] {
            let mut at_60 = [0.; 3];
            for fps in [60., 15., 30., 120.] {
                let mut desk = desk(&[(HOME, r)]);
                let spin = desk.objects[0].bottom().spin;
                let (peaks, away) = push(&mut desk, -1., fps);
                assert_eq!(away, None, "{r} at {fps}");
                let b = desk.objects[0].bottom();
                assert_eq!((b.x, b.y), (HOME, 500. - r));
                assert!((b.spin - spin).abs() < 1e-9 && !desk.has_flights());
                if fps == 60. {
                    at_60 = peaks;
                }
                for (a, b) in peaks.into_iter().zip(at_60) {
                    assert!((a - b).abs() < 0.1, "{r} at {fps}: {peaks:?} {at_60:?}");
                }
            }
            let most = at_60[2];
            assert!(
                (0.2..RIM * r).contains(&most) && most < lighter,
                "{r}: {most}"
            );
            lighter = most;
        }
    }

    #[test]
    fn a_lighter_one_takes_fewer_heaves_to_get_over_the_rim() {
        for (r, heave) in [
            (13., 0..1650),
            (16., 0..1650),
            (18., 1650..2450),
            (19., 2450..3760),
        ] {
            for fps in [15., 30., 60., 120.] {
                let mut desk = desk(&[(HOME, r)]);
                let (_, away) = push(&mut desk, 1., fps);
                assert!(
                    heave.contains(&(away.unwrap() as i32)),
                    "{r} at {fps}: {away:?}"
                );
                for _ in 0..120 {
                    desk.step(1. / 60.);
                }
                let rolled = desk.objects[0].bottom().x - HOME;
                assert!(
                    (15. ..25.).contains(&rolled) && !desk.has_flights(),
                    "{rolled}"
                );
            }
        }
    }

    #[test]
    fn it_stays_put_against_a_wall_and_never_enters_its_neighbour() {
        let mut at_wall = desk(&[(1000. - 16., 16.)]);
        assert_eq!(push(&mut at_wall, 1., 60.), ([0.; 3], None));
        let near = 2. * (24f64 * 30.).sqrt() + 1.5;
        let mut pair = desk(&[(HOME, 24.), (HOME + near, 30.)]);
        let (peaks, away) = push(&mut pair, 1., 60.);
        assert_eq!(away, None);
        assert!((peaks[2] - 1.5).abs() < 1e-9, "{peaks:?}");
        assert_eq!(pair.objects[1].bottom().x, HOME + near);
        assert_eq!(pair.objects[0].bottom().x, HOME);
    }

    fn rocking_ball() -> Desk {
        let mut desk = desk(&[(HOME, 24.)]);
        for i in 0..176 {
            desk.shove(0, 1., f64::from(i) * 1000. / 60.);
            desk.step(1. / 60.);
        }
        assert!(desk.objects[0].bottom().x > HOME + 3.);
        desk
    }

    #[test]
    fn a_rocking_ball_can_settle_against_a_new_wall() {
        let mut desk = rocking_ball();
        for _ in 0..600 {
            desk.step_on_desktop(1. / 60., Some(Rect::new(100., 430., 378., 70.)), &[]);
        }
        assert!(!desk.has_flights());
        assert_eq!(desk.objects[0].bottom().x, 502.);
    }

    #[test]
    fn a_hand_takes_it_out_of_the_hollow() {
        let mut desk = rocking_ball();
        let b = desk.objects[0].bottom();
        assert!(desk.grab([b.x, b.y], 0.));
        desk.drag([700., 400.], 0.1);
        desk.step(1. / 60.);
        assert_eq!(desk.objects[0].bottom().x, 700.);
        assert!(desk.rocking.is_none());
    }

    #[test]
    fn over_the_end_of_the_dock_it_falls() {
        let dock = Some(Rect::new(200., 430., 600., 70.));
        let mut desk = desk(&[(798., 24.)]);
        desk.step_on_desktop(1. / 60., dock, &[]);
        assert_eq!(desk.objects[0].bottom().y, 430. - 24.);
        for i in 0..400 {
            desk.shove(0, 1., f64::from(i) * 1000. / 60.);
            desk.step_on_desktop(1. / 60., dock, &[]);
        }
        let b = desk.objects[0].bottom();
        assert!(b.x >= 824. && b.y == 500. - 24., "{b:?}");
    }
}
