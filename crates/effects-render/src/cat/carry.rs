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
/// Tolerance for `f32` anchor rounding when detecting vertical drag direction.
const CARRY_Y_EPS: f64 = 1e-3;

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
    pub(super) fn advance(&mut self, pose: &Frame<'_>, end: f32) {
        let ms = pose.local_ms as f32;
        // A mode change retimes the clip. Resume the curve from the last visible height.
        if self.reduced != pose.reduced {
            self.curve_start = self.progress;
            self.local_start = ms;
            self.reduced = pose.reduced;
        }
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
    fn carry_origin_y(&self, snow: &Snow) -> f64 {
        let u = &self.drawing.uniforms;
        let lift = if u.slot < SLOTS as u32 && self.bed.fresh(snow, u.slot as usize) {
            self.bed.cat_lift(u, snow)
        } else {
            0.
        };
        f64::from(u.anchor[1] - lift)
    }

    fn carry_grounded(
        &self,
        starting: bool,
        prev_y: f64,
        anchor_y: f64,
        base: f64,
        contact: bool,
    ) -> bool {
        if !contact || self.drawing.frames.is_none() {
            return contact;
        }
        if anchor_y >= base {
            return true;
        }
        // In 3D, snow burial and unfolding hind paws can keep contact during a low upward lift.
        // Keep holding while lifting up or steady, and auto-release once lowered onto support.
        if starting {
            anchor_y >= prev_y - CARRY_Y_EPS
        } else {
            anchor_y > prev_y + CARRY_Y_EPS
        }
    }

    fn carry_to(&mut self, snow: &Snow, anchor: [f64; 2], starting: bool) -> bool {
        let prev_y = if starting {
            self.carry_origin_y(snow)
        } else {
            self.grip_y
        };
        self.grip_y = anchor[1];
        let [width, floor] = snow.params().screen.map(f64::from);
        let margin = self.schedule.timing().edge_margin.min(width * 0.5);
        let x = anchor[0].clamp(margin, width - margin);
        let dock = ledge(snow).filter(|d| (d.x..=d.x + d.width).contains(&x));
        let (slot, base) = dock.map_or((0, floor), |d| (DOCK, d.y));
        let fresh = self.bed.fresh(snow, slot);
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
        let contact = touches([0.; 2])
            || self
                .drawing
                .carried_paws
                .iter()
                .flatten()
                .copied()
                .any(touches);
        let grounded = self.carry_grounded(starting, prev_y, anchor[1], base, contact);
        let y = anchor[1].clamp(52.0_f64.min(base), base);
        self.drawing.uniforms.anchor = [x as f32, y as f32];
        self.drawing.uniforms.slot = SLOTS as u32;
        grounded
    }

    pub(super) fn pointer_input(
        &mut self,
        desk: &mut Desk,
        snow: &Snow,
        view: View<'_>,
        now: f64,
    ) -> Option<Event> {
        let command = desk.take_cat_command();
        // A disconnected screen can leave its release queued on the desk for a new resident.
        if self.drawing.count() == 0 {
            return None;
        }
        if let Some(carry) = desk.cat_carry(now) {
            self.perch = None;
            let starting = command == Some(CatCommand::PickUp)
                || !matches!(self.state, State::Carried | State::Dangle);
            if self.carry_to(snow, carry.anchor, starting) {
                desk.ground_cat();
                self.pendulum.reset();
                return Some(Event::Dropped { x: carry.anchor[0] });
            }
            self.pendulum
                .step(f64::from(snow.params().dt), carry.vx, snow.reduce_motion);
            return Some(if starting {
                Event::PickedUp
            } else {
                Event::Pressed
            });
        }
        self.pendulum.reset();
        match command {
            Some(CatCommand::Drop { anchor }) => {
                let grounded = self.carry_to(snow, anchor, false);
                self.perch = if grounded {
                    None
                } else {
                    self.drop_edge(snow, view, anchor)
                };
                Some(Event::Dropped { x: anchor[0] })
            }
            Some(CatCommand::Pet) => Some(Event::Petted),
            _ if desk.holding_cat() => Some(Event::Pressed),
            _ => None,
        }
    }

    pub(super) fn finish_frame(&mut self, snow: &Snow, active: bool) {
        self.needs_bed = active
            || self.perch.is_some()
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
        _visit: &Visit,
        _plow: &Plow,
        stage: Option<PathStage>,
    ) -> Option<CatTarget> {
        let drawing = self.visible()?;
        if matches!(
            self.state,
            State::Pounce | State::Carried | State::Dangle | State::Startled
        ) || self.state == State::Land
            && !(drawing.uniforms.land_t < 1.
                && drawing.frames.as_ref().is_some_and(FrameSet::reaching))
        {
            return None;
        }
        let params = snow.params();
        let u = &drawing.uniforms;
        let reliable = self.bed.fresh(snow, u.slot as usize);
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
        // Match cat_fs even while a grasp clears one of the low ball bits.
        const { assert!(effects_core::objects::BALLS < u32::BITS as usize) };
        if params.foreground_balls & (1 << 31) == 0 {
            for w in windows {
                target.push_occluder(w.frame);
            }
            if params.fade >= 1.0 && !self.skips_drag_fade() {
                let [x, y, w, h] = params.fade_rect.map(f64::from);
                target.push_occluder(Rect::new(x, y, w, h));
            }
        }
        if let Some(stage) = stage {
            for r in stage.bounds().into_iter().flatten() {
                target.push_occluder(r);
            }
        }
        let x0 = anchor[0] - art::REACH;
        let width = 2. * art::REACH;
        let tops = if reliable {
            self.bed.crests(snow, x0, width)
        } else {
            [anchor[1] - UNRELIABLE_BURIAL; SNOW_BINS]
        };
        target.set_snow(x0, width, tops);
        Some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::{DENSITIES, ObjectLayer};

    struct Rig {
        cat: Cat,
        desk: Desk,
        snow: Snow,
        rows: [[u32; COLS]; 2],
    }

    impl Rig {
        fn new(frames: Option<FrameSet>, snow_pt: u32, dock: Option<Rect>) -> Self {
            let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
            snow.set_dock(dock);
            let mut cat = Cat::new(17, &snow, CatTiming::default());
            cat.set_frames(frames);
            let value = snow_pt * crate::FIXED as u32;
            let rows = [[value; COLS], [value; COLS]];
            cat.set_bed(&rows, snow.params().into());
            let mut rig = Self {
                cat,
                desk: Desk::new(576., 324., &[]),
                snow,
                rows,
            };
            rig.step();
            rig
        }

        fn step(&mut self) -> State {
            self.cat.set_bed(&self.rows, self.snow.params().into());
            self.snow.step_objects_with_cat(
                &mut self.desk,
                ObjectLayer::Moving,
                &[],
                self.cat.elapsed_ms / 1000.,
                Some(0),
                Some(Play {
                    cat: &mut self.cat,
                    idle: None,
                    visit: &Visit::default(),
                    plow: &Plow::default(),
                }),
            );
            self.cat.state()
        }

        fn press(&mut self) -> ([f64; 2], [f64; 2]) {
            self.cat.set_bed(&self.rows, self.snow.params().into());
            let target = self
                .cat
                .hit_target(&self.snow, &[], &Visit::default(), &Plow::default(), None)
                .unwrap();
            let head = target.parts()[0].center;
            self.desk.set_cat(Some(target));
            assert!(self.desk.grab(head, self.cat.elapsed_ms / 1000.));
            (
                target.anchor,
                [head[0] - target.anchor[0], head[1] - target.anchor[1]],
            )
        }

        fn drag(&mut self, offset: [f64; 2], anchor: [f64; 2]) {
            self.desk.drag(
                [anchor[0] + offset[0], anchor[1] + offset[1]],
                self.cat.elapsed_ms / 1000.,
            );
        }
    }

    fn capture_bytes() -> Option<Vec<u8>> {
        let dir = captures();
        dir.is_dir()
            .then(|| std::fs::read(dir.join("ginger.mcat")).unwrap())
    }

    #[test]
    fn a_low_hold_keeps_the_opaque_paws_above_the_floor_and_dock() {
        let Some(bytes) = capture_bytes() else { return };
        for dock in [None, Some(Rect::new(56., 260., 272., 64.))] {
            let mut rig = Rig::new(Some(FrameSet::parse(bytes.clone()).unwrap()), 0, dock);
            let base = dock.map_or(324., |d| d.y) as f32;
            let (origin, offset) = rig.press();
            let mut previous = None;
            for n in 0..95 {
                if n < 70 {
                    rig.drag(
                        offset,
                        [origin[0] + 4. + f64::from(n) * 0.42, origin[1] - 2.],
                    );
                } else if n == 70 {
                    rig.desk.release(rig.cat.elapsed_ms / 1000.);
                }
                let state = rig.step();
                if n < 70 {
                    assert!(matches!(state, State::Carried | State::Dangle));
                }
                let draw = &rig.cat.drawing;
                let (_, pixels) = draw.preview_frame().unwrap();
                let [w, h] = FrameSet::SIZE;
                let h = h / 3;
                let root = draw.uniforms.anchor[1];
                if let Some(last) = previous.replace(root) {
                    assert!((root - last).abs() < 3.5, "{state:?} {n} {last} -> {root}");
                }
                let vertices = draw.vertices();
                let y0 = vertices[0].world[1];
                let dx = (vertices[1].world[1] - y0) / w as f32;
                let dy = (vertices[2].world[1] - y0) / h as f32;
                for (j, p) in pixels[..w * h * 4].chunks_exact(4).enumerate() {
                    if p[3] < 160 || p[..3] == [0; 3] {
                        continue;
                    }
                    let y = root + y0 + dx * ((j % w) as f32 + 0.5) + dy * ((j / w) as f32 + 0.5);
                    assert!(
                        y <= base + 0.51,
                        "paw clipped by {} pt at {state:?} frame {n}",
                        y - base
                    );
                }
            }
        }
    }

    #[test]
    fn captured_low_upward_drag_in_snow_keeps_hold_and_releases_when_lowered() {
        let Some(bytes) = capture_bytes() else {
            return;
        };
        for (snow_pt, dock, first_delta) in [
            (4, None, [3.9, -1.0]),
            (6, None, [3.9, -1.0]),
            (6, None, [0.0, -4.0]),
            (0, None, [0.0, -4.0]),
            (5, Some(Rect::new(56., 260., 272., 64.)), [3.9, -1.0]),
        ] {
            let mut rig = Rig::new(Some(FrameSet::parse(bytes.clone()).unwrap()), snow_pt, dock);
            let base = dock.map_or(324., |d| d.y);
            let snow_top = base - f64::from(snow_pt);
            let (origin, offset) = rig.press();
            let mut x = origin[0] + first_delta[0];
            let mut y = origin[1] + first_delta[1];
            rig.drag(offset, [x, y]);
            assert_eq!(rig.step(), State::Carried, "snow={snow_pt} dock={dock:?}");
            assert!(rig.desk.dragging_cat());

            // Slow upward pull (with interleaved stationary frames) through full lift into Dangle
            // while paws remain inside snow or unfold downward past support.
            let mut saw_paw_contact = false;
            let mut reached_dangle = false;
            for i in 0..32 {
                if i % 2 == 0 {
                    y -= 0.1;
                    x += 0.2;
                }
                rig.drag(offset, [x, y]);
                let state = rig.step();
                assert!(
                    matches!(state, State::Carried | State::Dangle),
                    "early cancel at frame {i} snow={snow_pt} y={y} state={state:?}"
                );
                assert!(rig.desk.dragging_cat());
                saw_paw_contact |= rig
                    .cat
                    .drawing
                    .carried_paws
                    .iter()
                    .flatten()
                    .any(|[_, dy]| y + f64::from(*dy) >= snow_top);
                reached_dangle |= state == State::Dangle;
            }
            assert!(
                saw_paw_contact,
                "snow={snow_pt} should exercise paw contact"
            );
            assert!(reached_dangle, "snow={snow_pt} should reach Dangle");

            // Lift clear above support, then lower gradually until real contact auto-releases.
            y = snow_top - 30.;
            rig.drag(offset, [x, y]);
            assert_eq!(rig.step(), State::Dangle);
            let mut landed_at = None;
            for _ in 0..40 {
                y += 1.0;
                rig.drag(offset, [x, y]);
                if rig.step() == State::Land {
                    landed_at = Some(y);
                    break;
                }
            }
            let landed_y = landed_at.expect("lowering should auto-release on contact");
            assert!(
                landed_y < base,
                "should release on paw/snow contact before base"
            );
            assert!(!rig.desk.holding());
            // Subsequent motion and mouse-up must not emit a second drop or a pet.
            rig.drag(offset, [x + 20., y - 30.]);
            rig.desk.release(rig.cat.elapsed_ms / 1000.);
            assert!(rig.desk.take_cat_command().is_none());
        }
    }

    #[test]
    fn captured_downward_first_drag_and_2d_flow_keep_single_release() {
        // 3D genuine downward drag on frame 1 releases once (in snow and on bare floor).
        if let Some(bytes) = capture_bytes() {
            for snow_pt in [0, 5] {
                let mut rig =
                    Rig::new(Some(FrameSet::parse(bytes.clone()).unwrap()), snow_pt, None);
                let (origin, offset) = rig.press();
                rig.drag(offset, [origin[0] + 2.0, origin[1] + 4.0]);
                assert_eq!(rig.step(), State::Land, "3D downward drag snow={snow_pt}");
                assert!(!rig.desk.holding());
                rig.drag(offset, [origin[0] + 10., origin[1] - 40.]);
                rig.desk.release(rig.cat.elapsed_ms / 1000.);
                assert!(rig.desk.take_cat_command().is_none());
            }
        }

        // 2D keeps the legacy immediate snow grounding on low anchor contact and single release.
        let mut rig = Rig::new(None, 6, None);
        let (origin, offset) = rig.press();
        rig.drag(offset, [origin[0] + 3.9, origin[1] - 1.0]);
        assert_eq!(rig.step(), State::Land);
        assert!(!rig.desk.holding());
        rig.desk.release(rig.cat.elapsed_ms / 1000.);
        assert!(rig.desk.take_cat_command().is_none());
    }
}
