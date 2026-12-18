use super::*;
use effects_core::{
    Window,
    objects::{CatCommand, CatPart, CatTarget, Desk, SNOW_BINS},
    star_path::Stage as PathStage,
};

/// Maximum snow burial in points when snow height readback is unavailable.
const UNRELIABLE_BURIAL: f64 = 6.0;
/// Share of a head/body tile's half-size inside the safe clickable ellipse.
const PART_INSET: f32 = 0.38;
const UNRELIABLE_SCALE: f64 = 0.75;
/// Cursor speed in pt/s that reaches full pendulum deflection.
const PENDULUM_VEL_SCALE: f64 = 600.0;
/// Maximum deflection in degrees (`maxVelocityDeflectionDeg.hips` / `reduceMotion.maxDeflectionDeg`).
const PENDULUM_MAX_DEG: [f64; 2] = [12.0, 4.0];
const PENDULUM_OMEGA: [f64; 2] = [16.0, 12.0];
const PENDULUM_ZETA: [f64; 2] = [0.45, 1.0];

/// Damped pendulum driven by horizontal cursor speed while the cat is carried.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pendulum {
    angle_deg: f64,
    omega: f64,
}

impl Pendulum {
    fn reset(&mut self) {
        self.angle_deg = 0.;
        self.omega = 0.;
    }

    pub(super) fn angle_deg(self) -> f64 {
        self.angle_deg
    }

    fn step(&mut self, dt: f64, vx: f64, reduced: bool) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        let mode = usize::from(reduced);
        let max_deg = PENDULUM_MAX_DEG[mode];
        let wn = PENDULUM_OMEGA[mode];
        let zeta = PENDULUM_ZETA[mode];
        let target = if vx.is_finite() {
            (vx / PENDULUM_VEL_SCALE).clamp(-1., 1.) * max_deg
        } else {
            0.
        };
        let total = dt.min(0.25);
        let steps = (total * 120.).ceil().max(1.) as usize;
        let h = total / steps as f64;
        for _ in 0..steps {
            let prev = self.angle_deg;
            let acc = wn * wn * (target - self.angle_deg) - 2. * zeta * wn * self.omega;
            self.omega += acc * h;
            self.angle_deg += self.omega * h;
            // Reduce Motion forbids counter-overshoot when returning to rest.
            if reduced && target == 0. && prev.signum() != 0. && self.angle_deg * prev < 0. {
                self.angle_deg = 0.;
                self.omega = 0.;
                break;
            }
        }
        if self.angle_deg.abs() > max_deg {
            self.angle_deg = self.angle_deg.clamp(-max_deg, max_deg);
            self.omega = 0.;
        }
        if target == 0. && self.angle_deg.abs() < 0.05 && self.omega.abs() < 0.5 {
            self.reset();
        }
    }
}

pub(super) struct Swing {
    pivot: Option<[f32; 2]>,
    rotation: (f32, f32),
}

impl Swing {
    pub(super) fn new(pose: &art::Pose, degrees: f32) -> Self {
        Self {
            pivot: (degrees != 0.).then(|| pose.sockets("carry").next().expect("lift grip")),
            rotation: degrees.to_radians().sin_cos(),
        }
    }

    pub(super) fn point(&self, point: [f32; 2]) -> [f32; 2] {
        let Some([x, y]) = self.pivot else {
            return point;
        };
        let (s, c) = self.rotation;
        let dx = point[0] - x;
        let dy = point[1] - y;
        [x + c * dx - s * dy, y + s * dx + c * dy]
    }

    #[cfg(test)]
    pub(super) fn part(&self, part: effects_core::rig::Part) -> effects_core::rig::Part {
        if self.pivot.is_none() {
            return part;
        }
        let (sa, ca) = self.rotation;
        let [c, s] = part.rotation;
        effects_core::rig::Part {
            origin: self.point(part.origin),
            rotation: [c * ca - s * sa, s * ca + c * sa],
            ..part
        }
    }
}

pub(super) fn parts(pose: &art::Pose) -> [Option<CatPart>; 3] {
    ["head", "chest", "hips"].map(|name| {
        let part = pose.part(name).filter(|part| part.opacity > 0.)?;
        let [_, _, w, h] = art::TEXTURE_TILES[part.tile];
        let [c, s] = part.rotation;
        Some(CatPart {
            center: [
                part.origin[0] + 0.5 * (c * w - s * h),
                part.origin[1] + 0.5 * (s * w + c * h),
            ]
            .map(f64::from),
            axes: [PART_INSET * w, PART_INSET * h].map(f64::from),
            rotation: part.rotation.map(f64::from),
        })
    })
}

impl Landing {
    pub(super) fn advance(&mut self, pose: &Frame<'_>, contact: f32, clip_ms: [u64; 2]) {
        let ms = pose.local_ms as f32;
        // A mode change retimes the clip. Resume the curve from the last visible height.
        if self.reduced != pose.reduced {
            self.curve_start = self.progress;
            self.local_start = ms;
            self.reduced = pose.reduced;
        }
        let end = if self.reduced {
            clip_ms[1] as f32
        } else {
            contact
        };
        let t = if end <= self.local_start {
            1.
        } else {
            ((ms - self.local_start) / (end - self.local_start)).clamp(0., 1.)
        };
        let ease = if self.reduced {
            t * t * (3. - 2. * t)
        } else {
            t * t
        };
        self.progress = self.curve_start + (1. - self.curve_start) * ease;
    }
}

impl Cat {
    fn carry_to(&mut self, snow: &Snow, anchor: [f64; 2]) -> bool {
        let [width, floor] = snow.params().screen.map(f64::from);
        let margin = self.schedule.timing().edge_margin.min(width * 0.5);
        let x = anchor[0].clamp(margin, width - margin);
        let dock = ledge(snow).filter(|d| (d.x..=d.x + d.width).contains(&x));
        let (slot, base) = dock.map_or((0, floor), |d| (DOCK, d.y));
        let fresh = self.bed.fresh(snow.params(), slot);
        let touches = |[dx, dy]: [f32; 2]| {
            let support = if fresh {
                base.min(f64::from(self.bed.snow_top(
                    snow.params(),
                    slot,
                    x as f32 + dx,
                )))
            } else {
                base
            };
            anchor[1] + f64::from(dy) >= support
        };
        // The lift tile can tuck every paw above the anchor. Never drag that anchor below support.
        let grounded = touches([0.; 2])
            || self
                .drawing
                .carried_paws
                .iter()
                .flatten()
                .copied()
                .any(touches);
        let y = anchor[1].clamp(52.0_f64.min(base), base);
        self.drawing.uniforms.anchor = [x as f32, y as f32];
        self.drawing.uniforms.slot = SLOTS as u32;
        grounded
    }

    pub(super) fn pointer_input(
        &mut self,
        desk: &mut Desk,
        snow: &Snow,
        now: f64,
    ) -> Option<Event> {
        let command = desk.take_cat_command();
        // A disconnected screen can leave its release queued on the desk for a new resident.
        if self.drawing.count() == 0 {
            return None;
        }
        if let Some(carry) = desk.cat_carry(now) {
            if self.carry_to(snow, carry.anchor) {
                desk.ground_cat();
                self.pendulum.reset();
                return Some(Event::Dropped { x: carry.anchor[0] });
            }
            self.pendulum
                .step(f64::from(snow.params().dt), carry.vx, snow.reduce_motion);
            return Some(
                if command == Some(CatCommand::PickUp)
                    || !matches!(self.state, State::Carried | State::Dangle)
                {
                    Event::PickedUp
                } else {
                    Event::Pressed
                },
            );
        }
        self.pendulum.reset();
        match command {
            Some(CatCommand::Drop { anchor }) => {
                self.carry_to(snow, anchor);
                Some(Event::Dropped { x: anchor[0] })
            }
            Some(CatCommand::Pet) => Some(Event::Petted),
            _ if desk.holding_cat() => Some(Event::Pressed),
            _ => None,
        }
    }

    pub(super) fn finish_frame(&mut self, snow: &Snow, active: bool) {
        self.needs_bed = active
            || matches!(self.state, State::Carried | State::Dangle | State::Land)
            || self.pointer_near(snow);
    }

    pub fn pointer_near(&self, snow: &Snow) -> bool {
        let Some((_, at)) = snow.pointer else {
            return false;
        };
        // Include the highest floor pile before the first readback arrives.
        let mut bounds = self.space();
        bounds.y -= 22.;
        bounds.height += 22.;
        bounds.contains(at) && self.visible().is_some()
    }

    pub fn hit_target(
        &self,
        snow: &Snow,
        windows: &[Window],
        visit: &Visit,
        plow: &Plow,
        stage: Option<PathStage>,
    ) -> Option<CatTarget> {
        let drawing = self.visible()?;
        if matches!(
            self.state,
            State::Pounce | State::Carried | State::Dangle | State::Land | State::Startled
        ) {
            return None;
        }
        let params = snow.params();
        let u = &drawing.uniforms;
        let reliable = self.bed.fresh(params, u.slot as usize);
        let lift = if reliable {
            self.bed.cat_lift(u, snow)
        } else {
            0.
        };
        let anchor = [u.anchor[0], u.anchor[1] - lift].map(f64::from);
        let mut target = CatTarget::new(anchor, params.screen.map(f64::from));
        for mut part in drawing.parts.iter().flatten().copied() {
            part.center[0] += anchor[0];
            part.center[1] += anchor[1];
            if !reliable {
                part.axes = part.axes.map(|a| a * UNRELIABLE_SCALE);
            }
            target.push_part(part);
        }
        if let Some(d) = snow.dock() {
            target.push_occluder(d);
        }
        for w in windows {
            target.push_occluder(w.frame);
        }
        if let Some(r) = visit.bounds() {
            target.push_occluder(r);
        }
        if let Some(r) = plow.bounds() {
            target.push_occluder(r);
        }
        if let Some(stage) = stage {
            for r in stage.bounds().into_iter().flatten() {
                target.push_occluder(r);
            }
        }
        if params.fade >= 1.0 {
            let [x, y, w, h] = params.fade_rect.map(f64::from);
            target.push_occluder(Rect::new(x, y, w, h));
        }
        let x0 = anchor[0] - art::REACH;
        let width = 2. * art::REACH;
        let tops = if reliable {
            self.bed.crests(params, x0, width)
        } else {
            [anchor[1] - UNRELIABLE_BURIAL; SNOW_BINS]
        };
        target.set_snow(x0, width, tops);
        Some(target)
    }
}
