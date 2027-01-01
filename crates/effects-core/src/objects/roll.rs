//! A loose ball rolling over the snow.
use super::play::CatBody;
use super::shove::touch;
use super::{Ball, Desk, Flight, Rect, TOUCH, surface_at};

/// Snow resists a rolling ball steadily, in points per second squared, and piles up ahead of a
/// fast one, per point. Together they stop a gentle push within a few balls and a hard flick
/// within a hand's width, without a cap on the release speed.
const DRAG: f64 = 500.0;
const PLOUGH: f64 = 0.012;
/// Slowest horizontal release or landing speed that keeps a ball rolling.
pub(super) const ROLL_MIN: f64 = 8.0;
const PUSH_SPEED: f64 = 800.;

/// Distance covered and speed left after rolling for `t` seconds from `speed`, integrated exactly
/// so that the frame rate cannot change where a ball stops.
pub(super) fn roll_for(speed: f64, t: f64) -> (f64, f64) {
    let ratio = (PLOUGH / DRAG).sqrt();
    let from = (ratio * speed).atan();
    let to = (from - (DRAG * PLOUGH).sqrt() * t).max(0.0);
    ((to.cos() / from.cos()).ln() / PLOUGH, to.tan() / ratio)
}

/// The speed that rolls a ball just `distance` points.
pub(super) fn speed_for(distance: f64) -> f64 {
    ((2.0 * PLOUGH * distance).exp_m1() * DRAG / PLOUGH).sqrt()
}

/// Seconds a ball at `speed` takes to cover `distance`; the time to stop if it never does.
fn roll_time(speed: f64, distance: f64) -> f64 {
    let from = ((PLOUGH / DRAG).sqrt() * speed).atan();
    let to = (from.cos() * (PLOUGH * distance).exp()).min(1.0).acos();
    (from - to).max(0.0) / (DRAG * PLOUGH).sqrt()
}

/// Snow a free ball pressed down since the last frame, from x to x.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Groove {
    pub path: [f64; 2],
    pub radius: f64,
    pub on_dock: bool,
    id: u64,
}

impl Desk {
    /// Keep the object id across stack reordering and the cat's drawing order.
    pub fn start_rolling(&mut self, ball: Ball) -> Option<u64> {
        let id = self.next_id;
        self.finish_clump(ball, 0.).then_some(id)
    }

    /// Drive the normal rolling solver. A turn moves the contact across the ball
    /// over several samples, and a fast hand can outrun it.
    pub fn push_snowball(&mut self, id: u64, x: f64, dx: f64, dt: f64) -> bool {
        let taken = self.grasp_id() == Some(id) || self.holding();
        let Some(o) = self.objects.iter_mut().find(|o| o.id == id) else {
            return false;
        };
        if let Some(f) = &mut o.flight {
            f.pushed = false;
            if !f.rolling || f.nudged || f.touching_cat || f.released {
                return false;
            }
        }
        if taken || o.balls.len() != 1 {
            return false;
        }
        let b = o.bottom();
        if (x - b.x).abs() > b.r + 40. + PUSH_SPEED * dt {
            if let Some(f) = &mut o.flight {
                f.vel[0] = f.vel[0].clamp(-120., 120.);
            }
            return false;
        }
        if dx == 0. || dt <= 0. {
            if let Some(f) = &mut o.flight {
                f.vel[0] = 0.;
            }
            return true;
        }
        let gap = x + dx.signum() * (b.r - TOUCH) - b.x;
        let step = (1.8 * dx.abs()).min(PUSH_SPEED * dt);
        o.flight = Some(Flight {
            vel: [gap.clamp(-step, step) / dt, 0.],
            rolling: true,
            pushed: true,
            ..Flight::default()
        });
        true
    }

    /// The grooves free balls have pressed since the last call.
    pub fn take_grooves(&mut self) -> Vec<Groove> {
        std::mem::take(&mut self.grooves)
    }

    pub(super) fn press(&mut self, id: u64, [from, to]: [f64; 2], radius: f64, on_dock: bool) {
        let path = [from.min(to), from.max(to)];
        if path[0] == path[1] {
            return;
        }
        // A frame can take several steps around the cat.
        if let Some(last) = self
            .grooves
            .iter_mut()
            .find(|g| g.id == id && g.on_dock == on_dock)
        {
            last.path = [last.path[0].min(path[0]), last.path[1].max(path[1])];
            return;
        }
        self.grooves.push(Groove {
            path,
            radius,
            on_dock,
            id,
        });
    }

    /// Advances a rolling single ball along the floor or Dock; returns whether it came to rest.
    pub(super) fn roll(
        &mut self,
        i: usize,
        dt: f64,
        flight: Flight,
        ledge: Option<Rect>,
        cat: Option<&mut CatBody>,
    ) -> bool {
        let (width, floor) = (self.width, self.floor);
        let id = self.objects[i].id;
        let start = self.objects[i].bottom();
        let r = start.r;
        let base = surface_at(ledge, floor, start.x);
        if start.y < base - r - 0.01 {
            let next = Flight {
                rolling: false,
                ..flight
            };
            self.objects[i].flight = Some(next);
            return self.fly(i, dt, next, &[], cat);
        }
        if dt <= 0.0 {
            return false;
        }
        let sign = flight.vel[0].signum();
        let speed = flight.vel[0].abs();
        let (distance, _) = roll_for(speed, dt);
        let free = start.x + sign * distance;
        let mut end = free.clamp(r, (width - r).max(r));
        let mut falls = false;
        let wall = self.wall(start, sign);
        if let Some(d) = ledge.filter(|_| wall.is_infinite()) {
            let right = d.x + d.width;
            if end < d.x {
                (end, falls) = (d.x - 1e-4, true);
            } else if end >= right {
                (end, falls) = (right, true);
            }
        } else if sign > 0.0 {
            end = end.min((wall - r).max(start.x));
        } else {
            end = end.max((wall + r).min(start.x));
        }
        for (k, o) in self.objects.iter().enumerate() {
            let other = o.bottom();
            if k == i
                || o.flight.is_some()
                || self.holding_balls(o.id)
                || (other.y + other.r - base).abs() > 0.5
                || (other.x - start.x) * sign <= 0.0
            {
                continue;
            }
            let near = other.x - sign * touch(start, other);
            if (end - near) * sign > 0.0 {
                end = if (near - start.x) * sign > 0.0 {
                    near
                } else {
                    start.x
                };
                falls = false;
            }
        }

        let blocked = end != free && !falls;
        let time = roll_time(speed, (end - start.x).abs()).min(dt);
        if let Some(cat) = cat
            && time > 0.0
            && cat.sweep(&mut self.objects[i], start, flight, time, width)
        {
            let to = self.objects[i].bottom().x;
            self.press(id, [start.x, to], r, base < floor);
            return false;
        }
        if flight.pushed {
            self.scoop(id, start.x, end, r, base < floor);
        } else {
            self.press(id, [start.x, end], r, base < floor);
        }
        let (_, left) = roll_for(speed, if end == free { dt } else { time });
        let object = &mut self.objects[i];
        let ball = &mut object.balls[0];
        ball.x = end;
        ball.y = base - r;
        ball.spin += (end - start.x) / r;
        let rests = !falls && (blocked || left == 0.0);
        // Over the edge it goes, even if it had only just got there.
        let left = if falls { left.max(ROLL_MIN) } else { left };
        object.flight = (!rests).then_some(Flight {
            vel: [sign * left, 0.0],
            rolling: !falls,
            pushed: flight.pushed && !falls,
            // Contact is only known to the cat's own sweep.
            touching_cat: object.flight.is_some_and(|f| f.touching_cat),
            ..flight
        });
        object.stack();
        rests
    }
}

#[cfg(test)]
mod tests;
