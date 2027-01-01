use super::*;
use crate::gather::object_windows;
use effects_core::{
    ObjectLayer, Window,
    cat::{Ball, Cue, NOSE},
    objects::{
        Body, Desk, ShatterEvent, ShatterSurface,
        play::{CatBody, HEAVY, View},
    },
};

/// Points between a ball's foot and the cat's within which they stand on the same surface.
const LEVEL: f64 = 4.;
const FREE: [f64; 2] = [f64::NEG_INFINITY, f64::INFINITY];
/// When the paws let go of the hugged ball.
const HUG_RELEASE_MS: f64 = 6_440.;
/// The head, chest and hips as a ball on the ground touches them.
const GIRTH: [f64; 3] = [12., 9., 11.];

pub struct Play<'a> {
    pub cat: &'a mut Cat,
    pub idle: Option<IdleSample>,
    pub visit: &'a Visit,
    pub plow: &'a Plow,
}

#[derive(Default)]
pub(super) struct Contact {
    spine: [[f32; 2]; 2],
    chest: [f32; 2],
    pub(super) socket: Option<[f32; 2]>,
    pub(super) insert: Option<usize>,
    ball: Option<usize>,
    pub(super) lift: f32,
}

impl Contact {
    pub(super) fn from_centers([head, chest, hips]: [[f32; 2]; 3]) -> Self {
        Self {
            spine: [head, hips],
            chest,
            ..Self::default()
        }
    }
}

impl Drawing {
    pub fn ball_layer(&self) -> Option<(usize, usize)> {
        Some((self.contact.ball?, self.contact.insert?))
    }

    /// A point of hers on the screen.
    fn on_screen(&self, [x, y]: [f32; 2]) -> [f64; 2] {
        let u = &self.uniforms;
        let at = [u.anchor[0] + x, u.anchor[1] + y - self.contact.lift];
        at.map(|v| f64::from(v) * self.size.0)
    }

    /// How far the snow under her lifts her.
    pub(super) fn lift(&self, bed: &Bed, snow: &Snow) -> f32 {
        bed.cat_lift(&self.uniforms(), snow) / self.size.0 as f32
    }

    /// The shader lifts the drawing from the live pile; contacts use the last
    /// completed copy, which trails it by a frame or two of slow accumulation.
    fn ground(&mut self, bed: &Bed, snow: &Snow) {
        self.contact.lift = self.lift(bed, snow);
    }

    /// How far the snow under her lifts her, as long as its reading is fresh.
    pub(super) fn fresh_lift(&self, bed: &Bed, snow: &Snow) -> f32 {
        let u = &self.uniforms;
        if u.slot < SLOTS as u32 && bed.fresh(snow, u.slot as usize) {
            self.lift(bed, snow)
        } else {
            0.
        }
    }

    /// Real 3D head center, as on bare ground.
    pub(super) fn bare_head(&self) -> Option<[f64; 2]> {
        self.preview_frame()?;
        let anchor = self.uniforms.anchor;
        let [x, y] = self.contact.spine[0];
        Some([anchor[0] + x, anchor[1] + y].map(f64::from))
    }

    /// The same including the fresh snow bed lift.
    pub(super) fn head_center(&self, bed: &Bed, snow: &Snow) -> Option<[f64; 2]> {
        let [x, y] = self.bare_head()?;
        Some([x, y - f64::from(self.fresh_lift(bed, snow))])
    }
}

impl Cat {
    pub fn state(&self) -> State {
        self.state
    }

    pub fn freeze(&mut self, desk: &mut Desk) {
        self.needs_bed = false;
        self.drawing.contact.ball = None;
        self.drawing.clear_footfalls();
        self.footfall_support = None;
        self.pending_paws.clear();
        self.attention.freeze();
        desk.release_grasp();
    }

    /// Loose balls roll out of her way while she is on the ground. A run passes in front of them,
    /// and so does the way to the box and out of it: pushed ahead of her, they would stop her all
    /// the time.
    fn make_way(&mut self, snow: &Snow, desk: &mut Desk) {
        let grounded = self.perch.is_none()
            && !self.schedule.in_box()
            && !matches!(
                self.state,
                State::Carried | State::Dangle | State::Dash | State::Leap | State::Climb
            );
        if !grounded {
            self.leaves_box = self.schedule.in_box();
            return self.schedule.set_limits(FREE);
        }
        self.drawing.ground(&self.bed, snow);
        if self.schedule.heads_for_box() {
            return self.schedule.set_limits(FREE);
        }
        let drawing = &self.drawing;
        let [head, hips] = drawing.contact.spine;
        let size = drawing.size.0;
        let centers = [head, drawing.contact.chest, hips].map(|at| drawing.on_screen(at));
        let body = Body {
            parts: std::array::from_fn(|i| (centers[i], GIRTH[i] * size)),
            paws: self
                .schedule
                .target()
                .filter(|_| matches!(self.state, State::Pounce | State::Hug | State::Shove))
                .map(|b| b.id),
            hit_speed: self.schedule.timing().impact_speed,
        };
        self.leaves_box &= desk.behind(&body);
        if self.leaves_box {
            return self.schedule.set_limits(FREE);
        }
        if let Some(radius) = desk.make_way(&body) {
            self.schedule.meet(radius / size);
        }
        let floor = f64::from(snow.params().screen[1]);
        let ground = self.dock_y.map_or(floor, |y| y * size);
        let x = f64::from(drawing.uniforms.anchor[0]) * size;
        let target = self.schedule.target().map(|b| b.id);
        let limits = desk.limits([x, ground], self.schedule.strength() * size, target);
        self.schedule.set_limits(limits.map(|x| x / size));
    }

    // Only a retreat needs a clear path past loose toys, the trunk and foreground windows.
    fn retreat_limits(&mut self, desk: &Desk, view: View<'_>) {
        let size = self.size();
        let [x, ground] = self.drawing.uniforms().anchor.map(f64::from);
        let head = ground - 52. * size;
        let mut limits = FREE;
        let mut avoid = |left: f64, right: f64| {
            if left <= x {
                limits[0] = limits[0].max(right);
            }
            if right >= x {
                limits[1] = limits[1].min(left);
            }
        };
        for ball in desk.balls() {
            let [rx, ry] = ball.axes();
            if ball.center_y() + ry > head && ball.center_y() - ry < ground {
                avoid(ball.x - rx, ball.x + rx);
            }
        }
        for r in view
            .windows
            .iter()
            .map(|w| w.frame)
            .chain(view.fade)
            .chain(desk.trunk())
        {
            if r.y < ground && r.y + r.height > head {
                // Leave the tail visible too.
                let tail = (REACH - NOSE) * size;
                avoid(r.x - tail, r.x + r.width + tail);
            }
        }
        self.schedule.set_limits(limits.map(|x| x / size));
    }

    fn sees_burst(&self, x: f64, surface: ShatterSurface) -> bool {
        let dock = match surface {
            ShatterSurface::Floor => false,
            ShatterSurface::Dock => true,
            ShatterSurface::Window(_) => return false,
        };
        let x = x / self.size();
        !self.covered && self.perch.is_none() && self.schedule.can_startle(x, dock)
    }

    fn shatter(&self, event: &ShatterEvent, view: View<'_>) -> Option<Event> {
        let x = event.impact_x;
        if event.plowed
            || event.balls.len() == 1 && event.balls[0].r < HEAVY
            || !self.sees_burst(x, event.surface)
            || !view.visible([x, event.surface_y - 1.])
        {
            return None;
        }
        let (_, radius) = crate::shatter::heap_size(event);
        Some(Event::Shattered {
            x: x / self.size(),
            dock: event.surface == ShatterSurface::Dock,
            radius: radius / self.size(),
            ago: (event.remaining_dt * 1000.).round() as u64,
        })
    }

    fn snow_contacts(&mut self, tracked: u32) -> PawPrints {
        let mut contacts = self.take_paw_prints();
        if tracked != 0 || !contacts.is_empty() {
            contacts.contact = self.drawing.crest_contact();
        }
        contacts
    }

    fn observe(&mut self, desk: &Desk, view: View<'_>, idle: Option<IdleSample>) -> Option<Event> {
        if self.perch.is_some() || self.schedule.in_box() {
            // Balls never rest on a window or in the box, so there is nothing to play with.
            return self.schedule.target().map(|b| Event::BallGone(b.id));
        }
        let [x, y] = self.drawing.uniforms.anchor.map(f64::from);
        let timing = self.schedule.timing();
        let size = self.size();
        // Their speeds stay as they are: a throw counts as much against a large cat.
        let mut balls = desk.play_balls(view).map(|(b, by)| {
            let ball = Ball {
                x: b.x / size,
                radius: b.radius / size,
                ..b
            };
            (ball, by / size)
        });
        // A ball that ends up on the Dock while the cat is on the floor, or the other way
        // round, is out of reach. One still in the air above may come down beside the cat.
        let other_level = |b: &Ball, by: f64| {
            let above = y - (by + b.radius);
            above < -LEVEL || above > LEVEL && b.speed == 0.
        };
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
                || other_level(&b, by)
                || (b.x - x).hypot(by - y + b.radius) > timing.notice_radius
            {
                return Some(Event::BallGone(b.id));
            }
            b.user_thrown |= target.user_thrown;
            let lead = timing.clip(State::Pounce).markers[0].0[0] as f64 / 1000.;
            let aim_x = desk.predict_play_x(b.id, lead).map_or(b.x, |x| x / size);
            self.schedule.aim(aim_x);
            return Some(Event::BallNear(b));
        }
        let working = idle.is_none_or(|s| s.stale || s.idle_ms < timing.quiet_ms);
        balls
            .filter(|(b, by)| {
                (timing.notice_speed..timing.impact_speed).contains(&b.speed)
                    && (b.user_thrown || !working)
                    && !other_level(b, *by)
                    && (b.x - x).hypot(by - y + b.radius) <= timing.notice_radius
                    && !(b.radius * size >= HEAVY
                        && self.state == State::Sit
                        && desk
                            .breaking_landing(b.id, view)
                            .is_some_and(|(x, surface)| self.sees_burst(x, surface)))
            })
            .min_by(|(a, _), (b, _)| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .map(|(b, _)| Event::BallNear(b))
    }
}

impl Play<'_> {
    pub(crate) fn step(
        &mut self,
        snow: &Snow,
        desk: &mut Desk,
        windows: &[Window],
        layer: ObjectLayer,
        now: f64,
    ) -> (bool, PawPrints) {
        let Self {
            ref mut cat,
            idle,
            visit,
            plow,
        } = *self;
        let p = snow.params();
        // Under Hesper's hand she keeps her size.
        let size = if visit.reaches_for_cat() {
            cat.size()
        } else {
            cat.resize()
        };
        desk.set_cat_size(size, windows);
        let world = World::new(snow, size);
        cat.tree = desk.tree_flank().map(|flank| flank.scaled(1. / size));
        cat.see_box(desk, true);
        cat.schedule.look_for_box(
            desk,
            world.screen,
            world.ledge(),
            cat.perch.is_none() && !visit.running() && !plow.running() && !snow.reduce_motion,
        );
        // In front of the windows neither the objects nor the cat are ever behind one.
        let obstacles = object_windows(layer, windows);
        if cat.drawing.frames.is_none() {
            desk.take_cat_command();
            cat.freeze(desk);
            let changed = desk.step_on_desktop(f64::from(p.dt), snow.dock(), obstacles);
            return (changed, PawPrints::default());
        }
        let [x, y, w, h] = p.fade_rect.map(f64::from);
        let fade = (p.fade >= 1.).then_some(Rect::new(x, y, w, h));
        let view = View {
            windows,
            dock: snow.dock(),
            fade,
        };
        let play_view = View {
            windows: obstacles,
            dock: snow.dock(),
            fade: fade.filter(|_| layer != ObjectLayer::Front),
        };
        let man = if let Some(x) = cat.schedule.snowman_from()
            && cat.perch.is_none()
            && !cat.covered
            && !visit.running()
            && !plow.running()
            && cat.dock_y.is_none_or(|y| {
                cat.dock_span == world.dock_span() && world.dock.is_some_and(|d| d.y == y)
            })
            && cat.drawing.contact.lift <= 7.5
        {
            desk.snowman([x, cat.dock_y.unwrap_or(world.screen[1])], play_view)
        } else {
            None
        };
        cat.schedule.set_snowman(man);
        let mut cursor = cat.elapsed_ms;
        let end = cursor + f64::from(p.dt) * 1000.;
        let input = cat.pointer_input(desk, world, view, now);
        let lifted = if desk.holding_ball() && cat.perch.is_none() && !cat.covered {
            desk.held_snowman()
                .filter(|b| play_view.visible([b.x, b.center_y()]))
                .map(|b| Event::Lifted {
                    x: b.x / size,
                    height: f64::from(cat.drawing.uniforms.anchor[1]) - b.center_y() / size,
                })
        } else {
            None
        };
        let playing = input.is_none()
            && !cat.petting
            && (desk.has_flights()
                || cat.schedule.target().is_some()
                || cat.schedule.impact().is_some());
        if !playing {
            // A complete drag may fit between two frames. Preserve its final position.
            let drop;
            let input = input.or(lifted);
            let signals = match input {
                Some(e @ Event::Dropped { .. }) => {
                    drop = [Event::PickedUp, e];
                    &drop[..]
                }
                _ => input.as_slice(),
            };
            // A catch belongs to the last displayed pose, even if the next tick crosses contact.
            let caught = (cat.schedule.catching_fall() || cat.schedule.vault_airborne())
                && matches!(signals.first(), Some(Event::PickedUp));
            let at = if caught { cursor } else { end };
            if caught {
                cat.landing = None;
            }
            if cat.schedule.retreating() {
                cat.retreat_limits(desk, play_view);
            }
            cat.step_at(world, idle, (visit, plow), at.floor() as u64, signals, view);
            cat.elapsed_ms = at;
            cat.finish_frame(snow, desk.holding_cat() || desk.holding_ball());
            let paws = cat.snow_contacts(p.track_mask);
            let changed = desk.step_on_desktop(f64::from(p.dt), snow.dock(), obstacles);
            cat.ride_along(desk);
            cat.make_way(snow, desk);
            return (changed, paws);
        }
        let mut burst = None;
        let mut hit = None;
        let mut caught = None;
        loop {
            let mut signals = [Event::HesperEnd; 6];
            let mut n = 0;
            let body = CatBody {
                size,
                spine: cat.drawing.contact.spine.map(|s| cat.drawing.on_screen(s)),
                rebound_speed: cat
                    .drawing
                    .preview_frame()
                    .map(|_| cat.schedule.timing().impact_speed),
                boxed: cat.schedule.in_box(),
                view: play_view,
                hit: None,
                splat: None,
            };
            if let Some(id) = cat.schedule.impact()
                && !body.touching(desk, id)
            {
                signals[n] = Event::BallGone(id);
                n += 1;
            }
            if burst.is_some() || cat.schedule.retreating() {
                cat.retreat_limits(desk, play_view);
            }
            for e in [
                burst.take(),
                lifted,
                hit.take(),
                caught.take(),
                cat.observe(desk, play_view, idle),
            ]
            .into_iter()
            .flatten()
            {
                signals[n] = e;
                n += 1;
            }
            let frame = cat.step_at(
                world,
                idle,
                (visit, plow),
                cursor.floor() as u64,
                &signals[..n],
                view,
            );
            let facing = frame.facing;
            let reduced = frame.reduced;
            let hugged = (frame.state == State::Hug).then_some(frame.local_ms);
            let shoving = (frame.state == State::Shove).then_some(frame.local_ms);
            let next = frame.next_change_ms;
            let action = frame
                .events
                .iter()
                .rev()
                .find(|e| e.ball.is_some())
                .copied();
            let drawing = &mut cat.drawing;
            drawing.ground(&cat.bed, snow);
            let captured = drawing.preview_frame().is_some();
            if captured
                && matches!(cat.state, State::Hug | State::Pounce)
                && let Some(ball) = cat.schedule.target()
                && let Some([x, y]) = &mut drawing.contact.socket
            {
                let [further, higher] = ball.grasp_offset();
                // The lap holds any ball by its middle.
                let lap = 6.;
                let out = f64::from(x.abs()) - lap;
                let out = out / (cat.schedule.timing().captured_grasp - lap);
                *x += (facing.sign() * further * out.clamp(0., 1.)) as f32;
                *y -= higher as f32;
                if let Some(ms) = hugged {
                    // Out of its dent into the trodden snow of the lap, then
                    // back down into the fresh snow it will roll through.
                    let up = (ms / 360.).min((HUG_RELEASE_MS - ms) / 240.).clamp(0., 1.);
                    let up = (up * up * (3. - 2. * up)) as f32;
                    *y += drawing.contact.lift * (1. - up);
                }
            }
            let socket = drawing.contact.socket.map(|s| drawing.on_screen(s));
            if let Some(event) = action
                && let Some(id) = event.ball
                && let Some(point) = socket
            {
                let radius = cat.schedule.timing().grasp_radius * size;
                // As many of her lengths as at her usual size.
                let force = size.sqrt();
                match event.cue {
                    Cue::BallContact => {
                        let [x, y] = if reduced { [90., -62.] } else { [165., -112.] };
                        let vel = [x * facing.sign(), y].map(|v| v * force);
                        desk.bat_with_velocity(id, point, vel, play_view);
                    }
                    Cue::PounceCatch if desk.can_catch(id, point, radius, play_view) => {
                        caught = Some(Event::Caught(id))
                    }
                    Cue::BallRelease if cat.state == State::Hug => {
                        desk.move_grasp(point);
                        desk.roll_grasp(130. * force * facing.sign());
                    }
                    Cue::BallAttach if !desk.grasp(id, point, radius, play_view) => {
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
            if let (Some(ms), Some(ball)) = (shoving, cat.schedule.target()) {
                desk.shove(ball.id, facing.sign(), ms);
            }
            let mut body = CatBody {
                size,
                spine: drawing.contact.spine.map(|s| drawing.on_screen(s)),
                rebound_speed: captured.then_some(cat.schedule.timing().impact_speed),
                boxed: cat.schedule.in_box(),
                view: play_view,
                hit: None,
                splat: None,
            };
            let before = desk.shatters().len();
            desk.step_with_cat(
                (until - cursor) / 1000.,
                snow.dock(),
                obstacles,
                captured.then_some(&mut body),
            );
            burst = desk.shatters()[before..]
                .iter()
                .find_map(|e| cat.shatter(e, play_view));
            hit = body.hit;
            cursor = until;
        }
        cat.elapsed_ms = end;
        cat.finish_frame(snow, true);
        let paws = cat.snow_contacts(p.track_mask);
        cat.ride_along(desk);
        cat.make_way(snow, desk);
        (desk.take_saved(), paws)
    }
}

#[cfg(test)]
mod tests;
