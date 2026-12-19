//! The cat observes flights and can take temporary possession of one loose ball.
use super::*;
use crate::cat::{self, Event};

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

pub struct CatBody<'a> {
    pub spine: [[f64; 2]; 2],
    pub view: View<'a>,
    pub hit: Option<Event>,
}

impl CatBody<'_> {
    // Each spine socket sits inside a roughly 22 pt wide chest or haunch.
    fn reach(b: Ball) -> [f64; 2] {
        let [x, y] = b.axes();
        [x + 11., y + 11.]
    }

    pub fn touching(&self, desk: &Desk, id: u64) -> bool {
        desk.objects.iter().any(|o| {
            let b = o.bottom();
            let [rx, ry] = Self::reach(b);
            o.id == id
                && o.balls.len() == 1
                && self.spine.iter().any(|[x, y]| {
                    ((b.x - x) / rx).powi(2) + ((b.center_y() - y) / ry).powi(2) <= 1.
                })
        })
    }

    pub(super) fn sweep(&mut self, id: u64, b: Ball, flight: Flight, dt: f64, width: f64) -> bool {
        let [vx, vy] = flight.vel;
        let [rx, ry] = Self::reach(b);
        let position = |t: f64| {
            [
                (b.x + t * vx).clamp(b.r, (width - b.r).max(b.r)),
                b.center_y() + (vy + GRAVITY * t * 0.5) * t,
            ]
        };
        // Chord error under gravity stays below 0.016 pt, even across the apex.
        let steps = ((dt * 120.).ceil() as usize).max(1);
        let mut a = position(0.);
        for i in 1..=steps {
            let end = position(dt * i as f64 / steps as f64);
            let dx = (end[0] - a[0]) / rx;
            let dy = (end[1] - a[1]) / ry;
            let travel = dx * dx + dy * dy;
            let first = self
                .spine
                .iter()
                .filter_map(|[cx, cy]| {
                    let x = (a[0] - cx) / rx;
                    let y = (a[1] - cy) / ry;
                    let gap = x * x + y * y - 1.;
                    if gap <= 0. {
                        return Some(0.);
                    }
                    let approach = -(x * dx + y * dy);
                    let d = approach * approach - travel * gap;
                    if approach <= 0. || d < 0. {
                        return None;
                    }
                    let t = (approach - d.sqrt()) / travel;
                    (t <= 1.).then_some(t)
                })
                .min_by(f64::total_cmp);
            if let Some(t) = first {
                let at = dt * ((i - 1) as f64 + t) / steps as f64;
                let p = position(at);
                let horizontal = if p[0] == b.x + at * vx { vx } else { 0. };
                let speed = horizontal.hypot(vy + at * GRAVITY);
                if !(at == 0. && flight.touching_cat)
                    && self.view.visible(p)
                    && !matches!(self.hit, Some(Event::BallContact{speed: previous,..}) if previous >= speed)
                {
                    self.hit = Some(Event::BallContact { id, speed });
                }
                return true;
            }
            a = end;
        }
        false
    }
}

impl Desk {
    pub fn has_flights(&self) -> bool {
        self.objects.iter().any(|o| o.flight.is_some())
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
            Some((
                cat::Ball {
                    id: o.id,
                    x: b.x,
                    radius: b.r,
                    speed: flight.vel[0].hypot(flight.vel[1]),
                    user_thrown: flight.dragged_from.is_some(),
                },
                b.center_y(),
            ))
        })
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

    pub fn bat(&mut self, id: u64, paw: [f64; 2], direction: f64, view: View<'_>) {
        if let Some(i) = self.touched(id, paw, view) {
            let [x, y] = if self.reduced_motion {
                [125., -80.]
            } else {
                [300., -165.]
            };
            self.objects[i].flight = Some(Flight {
                vel: [direction * x, y],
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
            saved_x: o.bottom().x,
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
            b.y = y - b.r * b.packing.strain();
        }
    }

    pub fn release_grasp(&mut self) {
        if let Some(g) = self.grasp.take()
            && let Some(o) = self.objects.iter_mut().find(|o| o.id == g.id)
        {
            o.flight = Some(Flight::default());
        }
    }

    pub fn release_grasp_with_velocity(&mut self, vel: [f64; 2]) {
        if let Some(g) = self.grasp.take()
            && let Some(o) = self.objects.iter_mut().find(|o| o.id == g.id)
        {
            o.flight = Some(Flight {
                vel,
                touching_cat: true,
                ..Flight::default()
            });
        }
    }
}
