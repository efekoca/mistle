use super::*;
use effects_core::{
    Window,
    cat::Cue,
    objects::{
        Desk,
        play::{CatBody, View},
    },
};

pub struct Play<'a> {
    pub cat: &'a mut Cat,
    pub idle: Option<IdleSample>,
    pub visit: &'a Visit,
    pub plow: &'a Plow,
}

/// Last completed floor and Dock rows, in the same fixed-point units as the shader.
pub(super) struct Bed([[u32; COLS]; 2]);

impl Default for Bed {
    fn default() -> Self {
        Self([[0; COLS]; 2])
    }
}

impl Bed {
    fn lift(&self, u: &Uniforms, snow: &Snow, slot: u32) -> f32 {
        let dock = slot == DOCK as u32;
        let [x0, width] = if dock {
            if snow.dock().is_some() {
                dock_surface(snow)
            } else {
                [u.from_dock_x0, u.from_dock_width]
            }
        } else {
            [0., snow.params().screen[0]]
        };
        let inv = 1. / COL_W.max(width / COLS as f32);
        let last = ((width * inv).ceil() as i32 - 1).clamp(0, COLS as i32 - 1);
        let radius = (4.5 * effects_core::visit::SCALE as f32 * inv).max(1.);
        let mut height = 0.;
        for (paw, load) in u.paws.into_iter().zip(u.weights) {
            if load == 0. {
                continue;
            }
            let x = u.anchor[0] + u.direction * paw - x0;
            let c = x * inv;
            let mut sum = 0.;
            let mut weight = 0.;
            for i in -2..=2 {
                let index = c.floor() as i32 + i;
                let t = ((index as f32 + 0.5 - c).abs() / radius).min(1.);
                let w = 1. - t * t * (3. - 2. * t);
                sum += w * self.0[dock as usize][index.clamp(0, last) as usize] as f32;
                weight += w;
            }
            let mut h = sum / (weight * crate::FIXED as f32);
            let [r, end, slope, square] = snow.params().dock_corner;
            let d = x.min(width - x);
            if dock && d <= end {
                continue;
            }
            if dock && d < r {
                let t = (d - end) * slope;
                h = (h * t * t * (3. - 2. * t) - r + (square - (r - d).powi(2)).max(0.).sqrt())
                    .max(0.);
            }
            height += h * load;
        }
        height - (0.3 * height).clamp(0., 6.)
    }
}

#[derive(Default)]
pub(super) struct Contact {
    spine: [[f32; 2]; 2],
    socket: Option<[f32; 2]>,
    insert: Option<usize>,
    ball: Option<usize>,
    lift: f32,
}

impl Contact {
    pub(super) fn new(pose: &art::Pose, state: State) -> Self {
        let mut spine = pose.sockets("spine");
        let a = spine.next().unwrap_or([0., -12.]);
        let socket = match state {
            State::Bat => pose.sockets("bat").next(),
            State::Pounce | State::Hug => pose.sockets("chest-grasp").next(),
            _ => None,
        };
        Self {
            spine: [a, spine.next().unwrap_or(a)],
            socket,
            insert: pose.ball().map(|(_, before)| before),
            ..Self::default()
        }
    }
}

impl Drawing {
    pub fn ball_layer(&self) -> Option<(usize, usize)> {
        Some((self.contact.ball?, self.contact.insert?))
    }

    fn world(&self, [x, y]: [f32; 2]) -> [f64; 2] {
        let u = &self.uniforms;
        [
            u.anchor[0] + x * u.direction,
            u.anchor[1] + y - self.contact.lift,
        ]
        .map(f64::from)
    }

    /// The shader lifts the drawing from the live pile; contacts use the last
    /// completed copy, which trails it by a frame or two of slow accumulation.
    fn ground(&mut self, bed: &Bed, snow: &Snow) {
        let u = &self.uniforms;
        let mut lift = bed.lift(u, snow, u.slot);
        if u.from_slot != u.slot && u.land_t < 1. {
            let from = bed.lift(u, snow, u.from_slot);
            lift = from + (lift - from) * u.land_t;
        }
        self.contact.lift = lift;
    }
}

impl Cat {
    pub fn set_bed(&mut self, rows: &[[u32; COLS]; 2]) {
        self.bed.0.copy_from_slice(rows);
    }

    /// Only play reads the rows back, so a cat alone adds no copy to the frame.
    pub fn wants_bed(&self) -> bool {
        self.playing
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn interrupt_grasp(&mut self, desk: &mut Desk) {
        self.drawing.contact.ball = None;
        desk.release_grasp();
    }

    fn observe(&mut self, desk: &Desk, view: View<'_>, idle: Option<IdleSample>) -> Option<Event> {
        let [x, y] = self.drawing.uniforms.anchor.map(f64::from);
        let timing = self.schedule.timing();
        let mut balls = desk.play_balls(view);
        if let Some(target) = self.schedule.target() {
            if self.state == State::Hug {
                return (self.drawing.contact.insert.is_some()
                    && desk.grasp_id() != Some(target.id))
                .then_some(Event::BallGone(target.id));
            }
            let Some((mut b, by)) = balls.find(|(b, _)| b.id == target.id) else {
                return Some(Event::BallGone(target.id));
            };
            if b.speed >= timing.impact_speed
                || (b.x - x).hypot(by - y + b.radius) > timing.notice_radius
            {
                return Some(Event::BallGone(b.id));
            }
            b.user_thrown |= target.user_thrown;
            self.schedule.aim(b.x);
            return Some(Event::BallNear(b));
        }
        let working = idle.is_none_or(|s| s.stale || s.idle_ms < timing.quiet_ms);
        balls
            .filter(|(b, by)| {
                (timing.notice_speed..timing.impact_speed).contains(&b.speed)
                    && (b.user_thrown || !working)
                    && (b.x - x).hypot(by - y + b.radius) <= timing.notice_radius
            })
            .min_by(|(a, _), (b, _)| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .map(|(b, _)| Event::BallNear(b))
    }
}

impl Play<'_> {
    pub(crate) fn step(
        self,
        snow: &Snow,
        desk: &mut Desk,
        windows: &[Window],
        obstacles: &[Window],
    ) -> bool {
        let Self {
            cat,
            idle,
            visit,
            plow,
        } = self;
        let p = snow.params();
        let [x, y, w, h] = p.fade_rect.map(f64::from);
        let view = View {
            windows,
            dock: snow.dock(),
            fade: (p.fade >= 1.).then_some(Rect::new(x, y, w, h)),
        };
        let mut cursor = cat.elapsed_ms;
        let end = cursor + f64::from(p.dt) * 1000.;
        cat.playing =
            desk.count() != 0 || cat.schedule.target().is_some() || cat.schedule.impact().is_some();
        if !cat.playing {
            cat.step_at(snow, idle, visit, plow, end.floor() as u64, &[]);
            cat.elapsed_ms = end;
            return desk.step_on_desktop(f64::from(p.dt), snow.dock(), obstacles);
        }
        let mut hit = None;
        let mut caught = None;
        loop {
            let mut signals = [Event::HesperEnd; 4];
            let mut n = 0;
            let body = CatBody {
                spine: cat.drawing.contact.spine.map(|s| cat.drawing.world(s)),
                view,
                hit: None,
            };
            if let Some(id) = cat.schedule.impact()
                && !body.touching(desk, id)
            {
                signals[n] = Event::BallGone(id);
                n += 1;
            }
            for e in [hit.take(), caught.take(), cat.observe(desk, view, idle)]
                .into_iter()
                .flatten()
            {
                signals[n] = e;
                n += 1;
            }
            let frame = cat.step_at(
                snow,
                idle,
                visit,
                plow,
                cursor.floor() as u64,
                &signals[..n],
            );
            let next = frame.next_change_ms;
            let action = frame
                .events
                .iter()
                .rev()
                .find(|e| e.ball.is_some())
                .copied();
            let drawing = &mut cat.drawing;
            drawing.ground(&cat.bed, snow);
            let socket = drawing.contact.socket.map(|s| drawing.world(s));
            if let Some(event) = action
                && let Some(id) = event.ball
                && let Some(point) = socket
            {
                let radius = cat.schedule.timing().grasp_radius;
                match event.cue {
                    Cue::BallContact => {
                        desk.bat(id, point, f64::from(drawing.uniforms.direction), view)
                    }
                    Cue::PounceCatch if desk.can_catch(id, point, radius, view) => {
                        caught = Some(Event::Caught(id))
                    }
                    Cue::BallRelease if cat.state == State::Hug => desk.move_grasp(point),
                    Cue::BallAttach if !desk.grasp(id, point, radius, view) => {
                        caught = Some(Event::BallGone(id));
                    }
                    _ => {}
                }
            }
            if cat.state == State::Hug
                && drawing.contact.insert.is_some()
                && let Some(point) = socket
            {
                desk.move_grasp(point);
            } else {
                desk.release_grasp();
            }
            drawing.contact.ball = desk.grasp_index();
            if caught.is_some() {
                continue;
            }
            if cursor >= end {
                break;
            }
            let until = next.map_or(end, |n| (n as f64).min(end));
            let mut body = CatBody {
                spine: drawing.contact.spine.map(|s| drawing.world(s)),
                view,
                hit: None,
            };
            desk.step_with_cat(
                (until - cursor) / 1000.,
                snow.dock(),
                obstacles,
                (!cat.hidden).then_some(&mut body),
            );
            hit = body.hit;
            cursor = until;
        }
        cat.elapsed_ms = end;
        desk.take_saved()
    }
}

#[cfg(test)]
mod tests;
