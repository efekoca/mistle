//! Loose balls roll out of the way of the cat's body, of the Dock's sides and of one another.
use super::play::{CLEAR, HEAVY};
use super::roll::speed_for;
use super::*;

/// How deep a ball at rest may sink into her coat before it has to move, in points.
const FUR: f64 = 1.;
/// How far from her coat a heavy ball comes to rest.
const AIR: f64 = 4.;
/// A ball with less than this left to go is against the wall.
const STUCK: f64 = 0.5;
/// Between the Dock and the screen edge a ball gets down through this many of its radii.
const SQUEEZE: f64 = 1.7;
/// Where it doesn't, it rolls back onto the Dock this fast, in points per second.
const BACK: f64 = 120.;

/// The cat as the balls on her lane feel her: a centre and a radius for each round part.
pub struct Body {
    pub parts: [([f64; 2], f64); 3],
    /// The ball she is playing with is hers to move.
    pub paws: Option<u64>,
    /// A ball at this speed runs into her.
    pub hit_speed: f64,
}

impl Body {
    /// Where ball `b` would come this near to her from the left and from the right, at its height.
    fn span(&self, b: Ball, near: f64) -> Option<[f64; 2]> {
        self.parts
            .iter()
            .fold(None, |span: Option<[f64; 2]>, &([x, y], r)| {
                let half = (b.r + r + near).powi(2) - (b.center_y() - y).powi(2);
                if half <= 0. {
                    return span;
                }
                let (left, right) = (x - half.sqrt(), x + half.sqrt());
                Some(span.map_or([left, right], |[a, b]| [a.min(left), b.max(right)]))
            })
    }
}

/// Two balls on the same ground touch closer than their radii when one is smaller.
pub(super) fn touch(a: Ball, b: Ball) -> f64 {
    2. * (a.r * b.r).sqrt()
}

impl Desk {
    /// Resting or rolling on its own.
    pub(super) fn loose(&self, o: &Object) -> bool {
        o.balls.len() == 1 && !self.holding_balls(o.id) && o.flight.is_none_or(|f| f.rolling)
    }

    /// What stops a ball on its way from `b` to the side of `sign`. An open end of the Dock lets it fall.
    pub(super) fn wall(&self, b: Ball, sign: f64) -> f64 {
        let edge = if sign > 0. { self.width } else { 0. };
        let Some(d) = self.last_dock.filter(|d| d.y + d.height >= b.y) else {
            return edge;
        };
        let right = d.x + d.width;
        if b.y + b.r <= d.y + STUCK && shelf(Some(d), self.floor).is_some() {
            let gap = if sign > 0. { self.width - right } else { d.x };
            if gap > STUCK && gap >= SQUEEZE * b.r {
                sign * f64::INFINITY
            } else if sign > 0. {
                right.min(edge)
            } else {
                d.x.max(edge)
            }
        } else if sign > 0. && b.x < d.x {
            d.x
        } else if sign < 0. && b.x >= right {
            right
        } else {
            edge
        }
    }

    /// Whatever ball `i` would run into on its way to the side of `sign`, and the room before it.
    pub(super) fn ahead(&self, i: usize, sign: f64) -> impl Iterator<Item = (usize, f64)> + '_ {
        let b = self.objects[i].bottom();
        self.objects.iter().enumerate().filter_map(move |(k, o)| {
            let other = o.bottom();
            let level = (other.y + other.r - b.y - b.r).abs() < STUCK;
            let further = (other.x - b.x) * sign;
            (k != i && level && further > 0. && !self.holding_balls(o.id))
                .then(|| (k, further - touch(b, other)))
        })
    }

    /// Rolls ball `i` on by `by` points, and any loose ball in its way. False if it is stuck.
    fn roll_away(&mut self, i: usize, by: f64) -> bool {
        let sign = by.signum();
        let b = self.objects[i].bottom();
        if (self.wall(b, sign) - b.x) * sign - b.r < STUCK {
            return false;
        }
        let next = self
            .ahead(i, sign)
            .filter(|&(_, room)| room < by.abs())
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((k, room)) = next
            && !(self.loose(&self.objects[k]) && self.roll_away(k, by - sign * room.max(0.)))
            && room < STUCK
        {
            return false;
        }
        let speed = speed_for(by.abs());
        let flight = self.objects[i].flight.get_or_insert_default();
        if flight.vel[0] * sign < speed {
            flight.vel = [sign * speed, 0.];
        }
        flight.rolling = true;
        flight.nudged = true;
        flight.touching_cat = true;
        true
    }

    /// Whether a loose ball lies behind her body.
    pub fn behind(&self, cat: &Body) -> bool {
        self.objects.iter().any(|o| {
            let b = o.bottom();
            let span = cat.span(b, 0.).filter(|_| self.loose(o));
            cat.paws != Some(o.id) && span.is_some_and(|[left, right]| left < b.x && b.x < right)
        })
    }

    /// Loose balls roll out of her body by the shorter way, or by the other if that is closed.
    /// Returns the radius of the largest one she pushes.
    pub fn make_way(&mut self, cat: &Body) -> Option<f64> {
        let mut pushed: Option<f64> = None;
        for i in 0..self.objects.len() {
            let o = &self.objects[i];
            let b = o.bottom();
            if cat.paws == Some(o.id) || !self.loose(o) {
                continue;
            }
            // One already on the move keeps clear, one at rest waits to be pushed.
            let (near, give) = match o.flight {
                Some(f) if b.r >= HEAVY * self.cat_size && f.vel[0].abs() < cat.hit_speed => {
                    (AIR, 0.)
                }
                Some(_) => (0., 0.),
                None => (0., FUR),
            };
            let Some([left, right]) = cat.span(b, near).map(|span| span.map(|x| x - b.x)) else {
                continue;
            };
            if left >= -give || right <= give {
                continue;
            }
            // Once on its way it doesn't turn back.
            let on = match o.flight.filter(|f| f.nudged) {
                Some(f) => f.vel[0] > 0.,
                None => right < -left,
            };
            let [first, other] = if on { [right, left] } else { [left, right] };
            if self.roll_away(i, first) || self.roll_away(i, other) {
                pushed = Some(pushed.map_or(b.r, |r| r.max(b.r)));
            }
        }
        pushed
    }

    /// How far to the left and to the right she can go from `at`: a ball as large as her `strength`
    /// stops her. The others pile up ahead of her against it, a wall or a snowman, and there she
    /// can push them no further. The ball she is after is left out.
    pub fn limits(&self, [x, ground]: [f64; 2], strength: f64, target: Option<u64>) -> [f64; 2] {
        let heavy = |o: &Object| self.loose(o) && o.bottom().r >= strength;
        [-1., 1.].map(|sign| {
            let ahead = || {
                self.objects.iter().filter(move |o| {
                    let b = o.bottom();
                    (b.y + b.r - ground).abs() < STUCK
                        && (b.x - x) * sign > 0.
                        && !self.holding_balls(o.id)
                        && target != Some(o.id)
                })
            };
            let pile = |end: f64| -> f64 {
                ahead()
                    .filter(|o| self.loose(o) && (end - o.bottom().x) * sign > 0.)
                    .map(|o| 2. * o.bottom().r)
                    .sum()
            };
            let from = Ball {
                y: ground,
                r: 0.,
                ..Ball::new(x, 0.)
            };
            let fixed = ahead().filter(|o| !self.loose(o) || heavy(o)).map(|o| {
                let stops = heavy(o);
                let wide = o.widest() + if stops { CLEAR * self.cat_size } else { 0. };
                (o.bottom().x - sign * wide, stops)
            });
            fixed
                .chain([(self.wall(from, sign), false)])
                .filter_map(|(end, stops)| {
                    let pile = pile(end);
                    (stops || pile > 0.).then_some(end - sign * pile)
                })
                .fold(sign * f64::INFINITY, |a, b| {
                    if (b - a) * sign < 0. { b } else { a }
                })
        })
    }

    /// A Dock that grows from `was` to `d` pushes along what stands beside it.
    pub(super) fn yield_to(&mut self, d: Rect, was: Option<Rect>, windows: &[Window]) {
        let sides = |r: Rect| [(r.x, -1.), (r.x + r.width, 1.)];
        for (k, (side, sign)) in sides(d).into_iter().enumerate() {
            let before = was.map_or(side, |r| sides(r)[k].0);
            let mut row: Vec<usize> = (0..self.objects.len())
                .filter(|&i| {
                    let o = &self.objects[i];
                    let b = o.bottom();
                    let outside = |side: f64| (b.x < side) == (sign < 0.);
                    (b.y + b.r - self.floor).abs() < STUCK
                        && !self.holding_balls(o.id)
                        && (outside(side) || outside(before))
                })
                .collect();
            row.sort_by(|&a, &b| {
                let x = |i: usize| self.objects[i].bottom().x * sign;
                x(a).total_cmp(&x(b))
            });
            let gap = if sign < 0. { side } else { self.width - side };
            // A small ball that stays put proves nothing for the wider ones behind it.
            let mut pushed: Vec<Ball> = Vec::new();
            for i in row {
                let o = &self.objects[i];
                let (b, wide) = (o.bottom(), o.widest());
                let out = if gap >= SQUEEZE * wide {
                    wide.min(gap - wide)
                } else {
                    wide
                };
                let x = pushed.iter().map(|p| p.x + sign * touch(*p, b));
                let x = x.fold(side + sign * out, |a, x| sign * (sign * a).max(sign * x));
                if (b.x - x) * sign >= 0. {
                    continue;
                }
                if !(wide..=self.width - wide).contains(&x) {
                    self.reposition(i, windows, true);
                    continue;
                }
                let o = &mut self.objects[i];
                o.balls[0].x = x;
                if o.balls.len() == 1 {
                    o.balls[0].spin += (x - b.x) / b.r;
                }
                o.stack();
                pushed.push(o.bottom());
                self.unsaved = true;
            }
        }
    }

    /// Spread the hand's travel over the arc. Radial projection alone accelerates
    /// without bound as the hand passes close to the corner.
    pub(super) fn carried_corner(d: Rect, b: &mut Ball, wide: f64, width: f64) {
        let top = d.y - b.y;
        let (side, sign, gap) = if b.x < d.x {
            (d.x, -1., d.x)
        } else {
            (d.x + d.width, 1., width - d.x - d.width)
        };
        let out = (b.x - side) * sign;
        if gap >= 2. * wide && (0. ..b.r).contains(&top) && out >= 0. && out.hypot(top) < b.r {
            let span = (b.r * b.r - top * top).sqrt();
            let angle = (top / b.r).acos() * out / span;
            b.x = side + sign * b.r * angle.sin();
            b.y = d.y - b.r * angle.cos();
        }
        Self::round_corner(d, b, wide, width, &mut [0.; 2]);
    }

    /// The Dock's sides and corners turn away what comes down beside it.
    pub(super) fn round_corner(d: Rect, b: &mut Ball, wide: f64, width: f64, vel: &mut [f64; 2]) {
        let right = d.x + d.width;
        let (corner, sign, gap) = if b.x < d.x {
            (d.x, -1., d.x)
        } else if b.x >= right {
            (right, 1., width - right)
        } else {
            return;
        };
        let out = (b.x - corner) * sign;
        if gap < SQUEEZE * wide {
            let top = d.y - (b.r * b.r - out * out).max(0.).sqrt();
            if b.y > top {
                b.y = top;
                *vel = [-sign * BACK, 0.];
            }
            return;
        }
        let wide = wide.min(gap - wide);
        let above = d.y - b.y;
        if above <= 0. {
            // Beside the glass.
            if out < wide {
                b.x = corner + sign * wide;
                vel[0] = sign * (vel[0] * sign).max(0.);
            }
        } else if out < wide && out.hypot(above) < b.r {
            // Over the corner, about which it rolls. Right above it, it would stand there for ever.
            let out = out.max(0.01);
            let long = out.hypot(above);
            let normal = [sign * out / long, -above / long];
            b.x = corner + sign * (out / long * b.r).min(wide);
            b.y = d.y + normal[1] * b.r;
            let into = (vel[0] * normal[0] + vel[1] * normal[1]).min(0.);
            vel[0] -= into * normal[0];
            vel[1] -= into * normal[1];
        }
    }
}

#[cfg(test)]
mod tests;
