use super::*;
use effects_core::{
    Window,
    objects::{CatCommand, CatTarget, Desk},
    star_path::Stage as PathStage,
};

/// Cursor speed in pt/s that reaches full pendulum deflection.
const PENDULUM_VEL_SCALE: f64 = 600.0;
/// Maximum deflection in degrees (`maxVelocityDeflectionDeg.hips` / `reduceMotion.maxDeflectionDeg`).
const PENDULUM_MAX_DEG: [f64; 2] = [12.0, 4.0];
const PENDULUM_OMEGA: [f64; 2] = [16.0, 12.0];
const PENDULUM_ZETA: [f64; 2] = [0.45, 1.0];
/// Tolerance for `f32` anchor rounding when detecting vertical drag direction.
const CARRY_Y_EPS: f64 = 1e-3;
const PAW_CLEARANCE: f64 = 8.;

/// How far the snow can lift her at most. A shattered snowman can lift either end of a leap above
/// the ambient pile.
fn max_lift(drawing: &Drawing, snow: &Snow) -> f64 {
    let u = &drawing.uniforms;
    let heaps = snow.params().heap.as_flattened();
    let heap = |slot: u32| heaps.get(slot as usize).copied().unwrap_or(0.);
    f64::from(crate::max_height(0) + heap(u.slot).max(heap(u.from_slot)))
}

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
    fn carry_grounded(
        &self,
        starting: bool,
        prev_y: f64,
        anchor_y: f64,
        base: f64,
        contact: bool,
    ) -> bool {
        if !contact {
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

    /// `risen` is how far the hand is above where it took her, if it has just begun to carry her.
    fn carry_to(&mut self, world: World<'_>, anchor: [f64; 2], risen: Option<f64>) -> bool {
        let snow = world.snow;
        let size = world.size as f32;
        let starting = risen.is_some();
        let prev_y = risen.map_or(self.grip_y, |up| anchor[1] + up);
        self.grip_y = anchor[1];
        let [width, floor] = world.screen;
        let margin = self.schedule.timing().edge_margin.min(width * 0.5);
        let x = anchor[0].clamp(margin, width - margin);
        self.hold_over_box([x, anchor[1]]);
        let shelf = world.ledge();
        let dock = shelf.filter(|d| (d.x..=d.x + d.width).contains(&x));
        let (slot, base) = match self.nest.filter(|_| self.over_box) {
            Some(nest) => (SLOTS, nest.seat()),
            None => dock.map_or((0, floor), |d| (DOCK, d.y)),
        };
        let fresh = self.bed.fresh(snow, slot);
        let touches = |[dx, dy]: [f32; 2]| {
            let support = if fresh {
                let at = (x as f32 + dx) * size;
                let top = self.bed.snow_top(snow.params(), slot, at);
                base.min(f64::from(top / size))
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
        let mut grounded = self.carry_grounded(starting, prev_y, anchor[1], base, contact);
        let mut y = anchor[1];
        // A sideways sweep can meet a higher ledge without the hand lowering her.
        if let Some(d) = shelf.filter(|d| !self.over_box && y > d.y - PAW_CLEARANCE) {
            let outside = (x - x.clamp(d.x, d.x + d.width)).abs();
            let t = (1. - outside / REACH).max(0.);
            y -= (y - d.y + PAW_CLEARANCE) * t * t * (3. - 2. * t);
            if dock.is_some() && !starting && anchor[1] <= prev_y + CARRY_Y_EPS {
                grounded = false;
            }
        }
        let y = y.clamp(52.0_f64.min(base), base);
        self.drawing.uniforms.anchor = [x as f32, y as f32];
        self.drawing.uniforms.slot = SLOTS as u32;
        grounded
    }

    /// The `view` is in screen points.
    pub(super) fn pointer_input(
        &mut self,
        desk: &mut Desk,
        world: World<'_>,
        view: View<'_>,
        now: f64,
    ) -> Option<Event> {
        let World { snow, size, .. } = world;
        let command = desk.take_cat_command();
        // A disconnected screen can leave its release queued on the desk for a new resident.
        if self.drawing.count() == 0 {
            return None;
        }
        if self.state == State::Land && self.drawing.uniforms.land_t < 1.
            || matches!(command, Some(CatCommand::Drop { .. }))
        {
            desk.cat_landing();
        }
        if let Some(carry) = desk.cat_carry(now) {
            self.perch = None;
            let starting = command == Some(CatCommand::PickUp)
                || !matches!(self.state, State::Carried | State::Dangle);
            let anchor = carry.anchor.map(|v| v / size);
            if self.carry_to(world, anchor, starting.then_some(carry.risen / size)) {
                desk.ground_cat();
                desk.cat_landing();
                self.pendulum.reset();
                return Some(Event::Dropped { x: anchor[0] });
            }
            let dt = f64::from(snow.params().dt);
            self.pendulum.step(dt, carry.vx / size, snow.reduce_motion);
            return Some(if starting {
                Event::PickedUp
            } else {
                Event::Pressed
            });
        }
        self.pendulum.reset();
        match command {
            Some(CatCommand::Drop { anchor }) => {
                let anchor = anchor.map(|v| v / size);
                let grounded = self.carry_to(world, anchor, None);
                self.perch = if grounded || self.over_box {
                    None
                } else {
                    let windows = world.windows(view.windows);
                    self.drop_edge(world, world.view(view, &windows), anchor)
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
            || self.passing.guest
            || self.perch.is_some()
            || self.flight.is_some()
            || matches!(
                self.state,
                State::Carried | State::Dangle | State::Land | State::Vault
            )
            || self.pointer_near(snow)
            || self.may_greet(snow);
    }

    fn may_greet(&self, snow: &Snow) -> bool {
        let (Some(at), Some(drawing)) = (snow.pointer_here(), self.visible()) else {
            return false;
        };
        let size = self.size();
        let (at, lift) = (at.map(|v| v / size), max_lift(drawing, snow) / size);
        let head = drawing.bare_head();
        head.is_some_and(|head| attention::may_reach(at, head, lift))
    }

    pub fn pointer_near(&self, snow: &Snow) -> bool {
        let (Some(at), Some(drawing)) = (snow.pointer_here(), self.visible()) else {
            return false;
        };
        // A crouching tail or falling paw can reach past the space set aside for a visitor.
        let corners = &drawing.vertices[..4];
        let anchor = drawing.uniforms().anchor;
        let spans = |i: usize, lift: f64| {
            let p = at[i] - f64::from(anchor[i]);
            corners.iter().any(|v| f64::from(v.world[i]) <= p + lift)
                && corners.iter().any(|v| f64::from(v.world[i]) >= p)
        };
        spans(0, 0.) && spans(1, max_lift(drawing, snow))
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
        let out_of_reach = match self.state {
            State::Pounce | State::Carried | State::Dangle | State::Startled => true,
            State::Hop | State::HopOut => true,
            State::Alarm | State::Spin | State::Dash | State::Leap | State::Alight => true,
            State::Climb => self.stage != Stage::Hold,
            State::Land => !(drawing.uniforms.land_t < 1. && self.schedule.catching_fall()),
            _ => false,
        };
        if out_of_reach {
            return None;
        }
        let params = snow.params();
        let u = &drawing.uniforms();
        let anchor = [u.anchor[0], u.anchor[1] - self.bed.cat_lift(u, snow)].map(f64::from);
        let outline = drawing.outline(anchor)?;
        let size = self.size();
        let mut target = CatTarget::new(anchor, params.screen.map(f64::from), outline);
        target.falling = self.state == State::Land || self.schedule.vault_airborne();
        target.boxed = self.behind_box;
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
        let x0 = anchor[0] - REACH * size;
        let width = 2. * REACH * size;
        if !self.schedule.in_box() {
            target.set_snow(x0, width, self.bed.crests(snow, x0, width));
        }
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
            cat.set_bed(&rows, (&snow).into());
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
            self.cat.set_bed(&self.rows, (&self.snow).into());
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
            self.cat.set_bed(&self.rows, (&self.snow).into());
            let target = self
                .cat
                .hit_target(&self.snow, &[], &Visit::default(), &Plow::default(), None)
                .unwrap();
            let [head, ..] = testing::parts(&self.cat, &target);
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

    #[test]
    fn a_drop_keeps_the_display_active_until_the_paws_land() {
        let mut rig = Rig::new(Some(testing::fixture_frames()), 0, None);
        let (_, offset) = rig.press();
        rig.drag(offset, [140., 100.]);
        rig.step();
        rig.desk.release(0.1);
        let mut falling = 0;
        for _ in 0..60 {
            let state = rig.step();
            let hit = rig
                .cat
                .hit_target(&rig.snow, &[], &Visit::default(), &Plow::default(), None);
            rig.desk.set_cat(hit);
            if state == State::Land && rig.cat.drawing.uniforms.land_t < 1. {
                assert!(rig.desk.following_hand());
                falling += 1;
            }
        }
        assert!(falling > 1);
        assert!(!rig.desk.following_hand());
    }

    #[test]
    fn a_level_hand_lifts_over_the_dock_without_dropping_her() {
        let dock = Rect::new(200., 260., 276., 64.);
        let mut rig = Rig::new(Some(testing::fixture_frames()), 0, Some(dock));
        let (_, offset) = rig.press();
        rig.drag(offset, [110., 200.]);
        rig.step();
        let mut was = 282.;
        for x in 110..250 {
            rig.drag(offset, [f64::from(x), 282.]);
            rig.step();
            let y = f64::from(rig.cat.drawing.uniforms.anchor[1]);
            assert!(rig.desk.holding_cat(), "{x}");
            assert!((y - was).abs() < 2., "{x}: {was} -> {y}");
            if x >= 200 {
                assert!(y <= 260.);
            }
            was = y;
        }
        rig.drag(offset, [250., 286.]);
        rig.step();
        assert!(!rig.desk.holding_cat());
    }

    #[test]
    fn a_low_hold_keeps_the_opaque_paws_above_the_floor_and_dock() {
        testing::require_cat_frames!();
        let bytes = testing::captured();
        for dock in [None, Some(Rect::new(56., 260., 272., 64.))] {
            let mut rig = Rig::new(
                Some(FrameSet::parse(bytes.clone(), CatCoat::Ginger).unwrap()),
                0,
                dock,
            );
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
                let (frames, index) = draw.shown().unwrap();
                let points = frames.solid_points(index);
                let root = draw.uniforms.anchor[1];
                if let Some(last) = previous.replace(root) {
                    assert!((root - last).abs() < 4., "{state:?} {n} {last} -> {root}");
                }
                let vertices = draw.vertices();
                let y0 = vertices[0].world[1];
                let w = points[0].len();
                let dx = (vertices[1].world[1] - y0) / w as f32;
                let dy = (vertices[2].world[1] - y0) / points.len() as f32;
                for (j, _) in points
                    .as_flattened()
                    .iter()
                    .enumerate()
                    .filter(|(_, on)| **on)
                {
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
        testing::require_cat_frames!();
        let bytes = testing::captured();
        for (snow_pt, dock, first_delta) in [
            (4, None, [3.9, -1.0]),
            (6, None, [3.9, -1.0]),
            (6, None, [0.0, -4.0]),
            (0, None, [0.0, -4.0]),
            (5, Some(Rect::new(56., 260., 272., 64.)), [3.9, -1.0]),
        ] {
            let mut rig = Rig::new(
                Some(FrameSet::parse(bytes.clone(), CatCoat::Ginger).unwrap()),
                snow_pt,
                dock,
            );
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
    fn downward_first_drag_releases_once() {
        // 3D genuine downward drag on frame 1 releases once (in snow and on bare floor).
        for snow_pt in [0, 5] {
            let mut rig = Rig::new(Some(testing::fixture_frames()), snow_pt, None);
            let (origin, offset) = rig.press();
            rig.drag(offset, [origin[0] + 2.0, origin[1] + 4.0]);
            assert_eq!(rig.step(), State::Land, "3D downward drag snow={snow_pt}");
            assert!(!rig.desk.holding());
            rig.drag(offset, [origin[0] + 10., origin[1] - 40.]);
            rig.desk.release(rig.cat.elapsed_ms / 1000.);
            assert!(rig.desk.take_cat_command().is_none());
        }
    }
}
