//! The cat observes flights and can take temporary possession of one loose ball.
use super::roll::roll_for;
use super::*;
use crate::cat::{self, Event};

const REBOUND: f64 = 0.15;
const REBOUND_MAX: f64 = 90.;
/// Radius of the largest ball that hops when a paw hits it.
pub(crate) const TOY: f64 = 10.;
/// How far a paw's toes reach past its socket to touch a larger one.
pub(crate) const TOES: f64 = 3.5;
/// From this radius up a ball doesn't roll along ahead of her, and never touches her face.
pub const HEAVY: f64 = 13.;
/// The room she leaves between her face and a ball she walks up to.
pub(crate) const CLEAR: f64 = 7.;

#[derive(Clone, Copy)]
pub(super) struct Grasp {
    pub id: u64,
    pub saved_x: f64,
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub windows: &'a [Window],
    pub dock: Option<Rect>,
    pub fade: Option<Rect>,
}

impl View<'_> {
    pub fn visible(self, p: [f64; 2]) -> bool {
        !self.dock.is_some_and(|r| r.contains(p))
            && !self.fade.is_some_and(|r| r.contains(p))
            && !self.windows.iter().any(|w| w.frame.contains(p))
    }
}

/// Snow knocked off a ball that hit the cat, thrown back along `normal`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splat {
    pub at: [f64; 2],
    pub normal: [f64; 2],
    pub speed: f64,
    pub radius: f64,
}

pub struct CatBody<'a> {
    /// How many times as large as in her rig she is.
    pub size: f64,
    pub spine: [[f64; 2]; 2],
    /// Captures have a head socket and can rebound a fast incoming ball.
    /// Vector art only has spine sockets and keeps its original hit response.
    pub rebound_speed: Option<f64>,
    /// In the Cozy Box, the front of which keeps off what rolls past.
    pub boxed: bool,
    pub view: View<'a>,
    pub hit: Option<Event>,
    pub splat: Option<Splat>,
}

impl CatBody<'_> {
    // Each spine socket sits inside a roughly 22 pt wide chest or haunch.
    fn reach(&self, b: Ball, head: bool) -> [f64; 2] {
        let fur = if head && self.rebound_speed.is_some() {
            [14., 12.]
        } else {
            [11., 11.]
        };
        let axes = b.axes();
        [0, 1].map(|i| axes[i] + fur[i] * self.size)
    }

    pub fn touching(&self, desk: &Desk, id: u64) -> bool {
        desk.objects.iter().any(|o| {
            let b = o.bottom();
            o.id == id
                && o.balls.len() == 1
                && self.spine.iter().enumerate().any(|(i, [x, y])| {
                    let [rx, ry] = self.reach(b, i == 0);
                    ((b.x - x) / rx).powi(2) + ((b.center_y() - y) / ry).powi(2) <= 1.
                })
        })
    }

    // Return true if the cat intercepted this segment before the next landing.
    pub(super) fn sweep(
        &mut self,
        object: &mut Object,
        b: Ball,
        flight: Flight,
        dt: f64,
        width: f64,
    ) -> bool {
        let id = object.id;
        let next = object.flight.as_mut().unwrap();
        next.touching_cat = false;
        if self.boxed && flight.rolling {
            return false;
        }
        let [vx, vy] = flight.vel;
        let position = |t: f64| {
            if flight.rolling {
                let (distance, _) = roll_for(vx.abs(), t);
                [
                    (b.x + vx.signum() * distance).clamp(b.r, (width - b.r).max(b.r)),
                    b.center_y(),
                ]
            } else {
                [
                    (b.x + t * vx).clamp(b.r, (width - b.r).max(b.r)),
                    b.center_y() + (vy + GRAVITY * t * 0.5) * t,
                ]
            }
        };
        // Chord error under gravity stays below 0.016 pt, even across the apex.
        let steps = ((dt * 120.).ceil() as usize).max(1);
        let mut a = position(0.);
        for i in 1..=steps {
            let end = position(dt * i as f64 / steps as f64);
            let first = self
                .spine
                .iter()
                .enumerate()
                .filter_map(|(k, &[cx, cy])| {
                    let [rx, ry] = self.reach(b, k == 0);
                    let dx = (end[0] - a[0]) / rx;
                    let dy = (end[1] - a[1]) / ry;
                    let travel = dx * dx + dy * dy;
                    let x = (a[0] - cx) / rx;
                    let y = (a[1] - cy) / ry;
                    let gap = x * x + y * y - 1.;
                    if gap <= 0. {
                        return Some((0., k));
                    }
                    let approach = -(x * dx + y * dy);
                    let d = approach * approach - travel * gap;
                    if approach <= 0. || d < 0. {
                        return None;
                    }
                    let t = (approach - d.sqrt()) / travel;
                    (t <= 1.).then_some((t, k))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((t, k)) = first {
                next.touching_cat = true;
                let at = dt * ((i - 1) as f64 + t) / steps as f64;
                let p = position(at);
                let (horizontal, vertical) = if flight.rolling {
                    (vx.signum() * roll_for(vx.abs(), at).1, 0.)
                } else {
                    (
                        if p[0] == b.x + at * vx { vx } else { 0. },
                        vy + at * GRAVITY,
                    )
                };
                let speed = horizontal.hypot(vertical);
                if (at == 0. && flight.touching_cat) || !self.view.visible(p) {
                    return false;
                }
                if !matches!(self.hit, Some(Event::BallContact{speed: previous,..}) if previous >= speed)
                {
                    let [head, hips] = self.spine.map(|s| s[0]);
                    self.hit = Some(Event::BallContact {
                        id,
                        speed,
                        rear: (p[0] - self.spine[k][0]) * (head - hips) < 0.,
                    });
                }
                if self
                    .rebound_speed
                    .is_some_and(|threshold| speed >= threshold)
                {
                    // Use the normal at first contact, before even a low-rate
                    // frame can carry the ball past the face. Soft snow crumbles
                    // on the fur instead of bouncing, and drops at the cat's feet.
                    let [rx, ry] = self.reach(b, k == 0);
                    let nx = (p[0] - self.spine[k][0]) / rx.powi(2);
                    let ny = (p[1] - self.spine[k][1]) / ry.powi(2);
                    let ny = if flight.rolling { ny.min(0.) } else { ny };
                    let closing = -(horizontal * nx + vertical * ny);
                    if closing > 0. {
                        let length = nx.hypot(ny);
                        let normal = [nx / length, ny / length];
                        let rebound = (REBOUND * closing / length).min(REBOUND_MAX);
                        object.balls[0].x = p[0];
                        object.balls[0].y = b.y + (p[1] - b.center_y());
                        next.rolling = flight.rolling && ny == 0.;
                        next.vel = normal.map(|n| n * rebound);
                        self.splat = Some(Splat {
                            at: [p[0] - normal[0] * b.r, p[1] - normal[1] * b.r],
                            normal,
                            speed,
                            radius: b.r,
                        });
                        return true;
                    }
                }
                return false;
            }
            a = end;
        }
        false
    }
}

impl Desk {
    /// The first object on either side has to be the snowman itself. No rolling a
    /// loose ball into the stack to make room for the last step.
    /// The cat's place and the snowman's are in its own points.
    pub fn snowman(&self, from: [f64; 2], view: View<'_>) -> Option<cat::Snowman> {
        let [x, ground] = from.map(|v| v * self.cat_size);
        let distance = |o: &Object| (o.bottom().x - x).abs();
        [-1., 1.]
            .into_iter()
            .filter_map(|sign| {
                self.objects
                    .iter()
                    .filter(|o| {
                        let b = o.bottom();
                        (b.y + b.r - ground).abs() < 0.5 && (b.x - x) * sign > 0.
                    })
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            })
            .filter(|o| {
                o.balls.len() >= 2
                    && o.widest() == o.bottom().r
                    // A wall can pinch off the spread, a hard landing can flatten the base.
                    && (0.35..=0.85).contains(&(o.bottom().spread / self.cat_size))
                    && !o.near
                    && o.flight.is_none()
                    && !self.holding_balls(o.id)
                    && !view.windows.iter().any(|w| o.meets(&w.frame))
                    && !view.fade.is_some_and(|r| o.meets(&r))
            })
            .map(|o| {
                let b = o.bottom();
                cat::Snowman {
                    id: o.id,
                    x: b.x / self.cat_size,
                    radius: b.r / self.cat_size,
                    ground: from[1],
                }
            })
            .filter(|m| m.fits(from[0]))
            .min_by(|a, b| {
                let away = |m: &cat::Snowman| (m.x - from[0]).abs();
                away(a).total_cmp(&away(b))
            })
    }

    pub fn held_snowman(&self) -> Option<Ball> {
        let Hold::Balls { id, .. } = self.hold.as_ref()? else {
            return None;
        };
        self.objects
            .iter()
            .find(|o| o.id == *id && o.balls.len() > 1)
            .map(Object::bottom)
    }

    /// A large ball that will break on this lane is no toy to spring at on its way down.
    pub fn breaking_landing(&self, id: u64, view: View<'_>) -> Option<(f64, ShatterSurface)> {
        let i = self.objects.iter().position(|o| o.id == id)?;
        let flight = self.objects[i]
            .flight
            .filter(|f| f.user_released && !f.rolling)?;
        let ledge = shelf(view.dock, self.floor);
        let impact = self.breaking_impact(i, f64::INFINITY, flight, ledge, view.windows)?;
        Some((impact.x, impact.surface))
    }

    /// Impacts on the cat since the last call.
    pub fn take_splats(&mut self) -> Vec<Splat> {
        std::mem::take(&mut self.splats)
    }

    pub fn has_flights(&self) -> bool {
        self.rocking.is_some() || self.objects.iter().any(|o| o.flight.is_some())
    }

    pub fn grasp_id(&self) -> Option<u64> {
        self.grasp.map(|g| g.id)
    }

    pub fn grasp_index(&self) -> Option<usize> {
        let id = self.grasp_id()?;
        let mut index = 0;
        for o in &self.objects {
            if o.id == id {
                return Some(index);
            }
            index += o.balls.len();
        }
        None
    }

    pub fn play_balls(&self, view: View<'_>) -> impl Iterator<Item = (cat::Ball, f64)> {
        self.objects.iter().filter_map(move |o| {
            if o.balls.len() != 1 || self.holding_balls(o.id) {
                return None;
            }
            let b = o.bottom();
            if !(0. ..self.floor).contains(&b.center_y()) || !view.visible([b.x, b.center_y()]) {
                return None;
            }
            let flight = o.flight.unwrap_or_default();
            let user_thrown = flight.dragged_from.is_some();
            // Gravity accelerates any airborne drop past impact_speed within 16 pt;
            // track horizontal travel for play while still letting vertical drops register.
            // What she pushes along herself doesn't count.
            let speed = if o.flight.is_some() && (!flight.nudged || user_thrown) {
                let vx = flight.vel[0].abs();
                if flight.rolling {
                    vx
                } else {
                    vx.max(flight.vel[1].abs().min(16.))
                }
            } else {
                0.
            };
            Some((
                cat::Ball {
                    id: o.id,
                    x: b.x,
                    radius: b.r,
                    speed,
                    user_thrown,
                },
                b.center_y(),
            ))
        })
    }

    /// Predicted horizontal position of ball `id` after `dt` seconds of rolling.
    pub fn predict_play_x(&self, id: u64, dt: f64) -> Option<f64> {
        let o = self.objects.iter().find(|o| o.id == id)?;
        let b = o.bottom();
        let Some(flight) = o.flight.filter(|f| f.rolling) else {
            return Some(b.x);
        };
        let vx = flight.vel[0];
        let (distance, _) = roll_for(vx.abs(), dt.max(0.));
        Some((b.x + vx.signum() * distance).clamp(b.r, (self.width - b.r).max(b.r)))
    }

    fn touched(&self, id: u64, point: [f64; 2], view: View<'_>) -> Option<usize> {
        if !view.visible(point) || !self.play_balls(view).any(|(b, _)| b.id == id) {
            return None;
        }
        self.objects.iter().position(|o| {
            let b = o.bottom();
            let [rx, ry] = b.axes();
            o.id == id
                && ((point[0] - b.x) / rx).powi(2) + ((point[1] - b.center_y()) / ry).powi(2) <= 1.
        })
    }

    /// A paw sends the ball off at `vel`. One larger than a toy only rolls, and slower.
    pub fn bat_with_velocity(&mut self, id: u64, paw: [f64; 2], vel: [f64; 2], view: View<'_>) {
        let toy = TOY * self.cat_size;
        let big = |o: &Object| o.id == id && o.bottom().r > toy;
        let toes = if self.objects.iter().any(big) {
            vel[0].signum() * TOES * self.cat_size
        } else {
            0.
        };
        if let Some(i) = self.touched(id, [paw[0] + toes, paw[1]], view) {
            let size = self.objects[i].bottom().r / toy;
            let rolling = size > 1.;
            self.objects[i].flight = Some(Flight {
                vel: if rolling {
                    [vel[0] / size.sqrt(), 0.]
                } else {
                    vel
                },
                rolling,
                touching_cat: true,
                ..Flight::default()
            });
        }
    }

    pub fn can_catch(&self, id: u64, socket: [f64; 2], radius: f64, view: View<'_>) -> bool {
        self.touched(id, socket, view)
            .is_some_and(|i| self.objects[i].bottom().r <= radius)
    }

    pub fn grasp(&mut self, id: u64, socket: [f64; 2], radius: f64, view: View<'_>) -> bool {
        if self.grasp.is_some() || !self.can_catch(id, socket, radius, view) {
            return false;
        }
        let o = self.objects.iter_mut().find(|o| o.id == id).unwrap();
        self.grasp = Some(Grasp {
            id,
            saved_x: o.kept_x(),
        });
        o.flight = None;
        o.pack(0., self.width, false, true);
        self.move_grasp(socket);
        true
    }

    pub fn move_grasp(&mut self, [x, y]: [f64; 2]) {
        let Some(id) = self.grasp_id() else { return };
        if let Some(o) = self.objects.iter_mut().find(|o| o.id == id) {
            let b = &mut o.balls[0];
            b.x = x;
            b.y = y;
        }
    }

    pub fn release_grasp(&mut self) {
        if let Some(g) = self.grasp.take()
            && let Some(o) = self.objects.iter_mut().find(|o| o.id == g.id)
        {
            o.flight = Some(Flight::default());
        }
    }

    /// The paws push the held ball away along the ground at `speed`.
    pub fn roll_grasp(&mut self, speed: f64) {
        if let Some(g) = self.grasp.take()
            && let Some(o) = self.objects.iter_mut().find(|o| o.id == g.id)
        {
            o.flight = Some(Flight {
                vel: [speed, 0.],
                rolling: true,
                touching_cat: true,
                ..Flight::default()
            });
        }
    }
}
