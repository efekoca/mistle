use super::*;
use effects_core::{
    DENSITIES, ObjectLayer,
    cat::Ball,
    objects::{BALLS, Saved},
};

const CLEAR: View<'static> = View {
    windows: &[],
    dock: None,
    fade: None,
};
const RATES: [usize; 4] = [15, 20, 30, 60];

fn cases() -> impl Iterator<Item = (usize, Facing)> {
    RATES
        .into_iter()
        .flat_map(|fps| [Facing::Right, Facing::Left].map(move |f| (fps, f)))
}

struct Game {
    cat: Cat,
    desk: Desk,
    snow: Snow,
}

impl Game {
    fn new(fps: usize, timing: CatTiming) -> Self {
        let snow = Snow::new(576., 324., DENSITIES[0].1, fps as f32);
        Self {
            cat: Cat::new(17, &snow, timing),
            desk: Desk::new(576., 324., &[]),
            snow,
        }
    }

    fn face(&mut self, facing: Facing) {
        if facing == Facing::Right {
            return;
        }
        let ball = Ball {
            id: 7,
            x: f64::from(self.cat.drawing.uniforms.anchor[0]) - 70.,
            speed: 80.,
            radius: 8.,
            user_thrown: true,
        };
        let visit = Visit::default();
        let plow = Plow::default();
        let duration = self
            .cat
            .schedule
            .timing()
            .clip(State::Turn)
            .for_posture(true)
            .duration[self.snow.reduce_motion as usize];
        for (ms, event) in [(0, Event::BallNear(ball)), (1, Event::BallGone(ball.id))] {
            let f = self
                .cat
                .step_at(&self.snow, None, (&visit, &plow), ms, &[event], CLEAR);
            assert!(f.seated_turn);
        }
        let f = self
            .cat
            .step_at(&self.snow, None, (&visit, &plow), duration, &[], CLEAR);
        assert_eq!((f.state, f.facing), (State::Sit, facing));
        self.cat.elapsed_ms = duration as f64;
    }

    fn throw(&mut self, dx: f64, height: f64, vx: f64, vy: f64) {
        let x = self.cat.drawing.uniforms.anchor[0] as f64 + dx;
        self.desk.add(x);
        assert!(self.desk.grab([x, 316.], 0.));
        let y = 316. - height;
        self.desk.drag([x - vx * 0.07, y - vy * 0.07], 0.1);
        self.desk.drag([x, y], 0.17);
        self.desk.release(0.17);
    }

    fn step(&mut self) -> State {
        self.tick(&[], None)
    }

    fn tick(&mut self, windows: &[Window], idle: Option<IdleSample>) -> State {
        self.snow.step_objects_with_cat(
            &mut self.desk,
            ObjectLayer::Moving,
            windows,
            self.cat.elapsed_ms / 1000.,
            Some(0),
            Some(Play {
                cat: &mut self.cat,
                idle,
                visit: &Visit::default(),
                plow: &Plow::default(),
            }),
        );
        self.cat.state
    }

    fn hug(fps: usize, facing: Facing) -> Self {
        let mut g = Self::new(
            fps,
            CatTiming {
                pounce_percent: 100,
                ..CatTiming::default()
            },
        );
        g.face(facing);
        let sign = facing.sign();
        g.throw(66. * sign, 10., -150. * sign, -30.);
        let mut pounce = false;
        for _ in 0..2 * fps {
            pounce |= g.step() == State::Pounce;
            if g.desk.grasp_id().is_some() {
                break;
            }
        }
        assert!(pounce, "{fps} {:?}", g.cat.state);
        assert_eq!(g.cat.state, State::Hug);
        assert!(g.desk.grasp_id().is_some());
        g
    }
}

#[test]
fn one_impulse_at_the_clip_marker_and_no_impulse_on_a_miss() {
    for (fps, facing) in cases() {
        for reduced in [false, true] {
            for miss in [false, true] {
                let mut g = Game::new(fps, CatTiming::default());
                g.snow.set_reduce_motion(reduced);
                g.face(facing);
                let sign = facing.sign();
                g.throw(sign * if miss { 62. } else { 42. }, 8., -150. * sign, 0.);
                let marker = if reduced { 0.33 } else { 0.23 };
                let mut changes = 0;
                let mut last = 0.;
                let mut moving = false;
                for i in 1..=fps {
                    let state = g.step();
                    let b = g.desk.balls().next().unwrap();
                    if i == 1 {
                        assert_eq!(state, State::Bat);
                    }
                    let forward = i > 1 && (b.x - last) * sign > 0.;
                    if forward && !moving {
                        changes += 1;
                        let dt = i as f64 / fps as f64 - marker;
                        assert!(dt > 0. && dt <= 1. / fps as f64);
                        let expected = sign * if reduced { 125. } else { 300. };
                        assert!(
                            (b.x - last - expected * dt).abs() < 0.001,
                            "{fps} {reduced} {dt} {}",
                            b.x - last
                        );
                        assert!(b.y < 316.);
                    }
                    moving = forward;
                    last = b.x;
                }
                assert_eq!(changes, usize::from(!miss), "{fps} {reduced} {miss}");
                assert_eq!(g.desk.take_new_snowman(), None);
            }
        }
    }
}

#[test]
fn real_ball_follows_the_grasp_and_kicks_forward_at_release_even_at_capacity() {
    for (fps, facing) in cases() {
        let mut g = Game::hug(fps, facing);
        let saved = g.desk.saved();
        let seed = g.desk.balls().next().unwrap().seed();
        for i in 1..BALLS {
            assert!(g.desk.add(300. + i as f64 * 10.));
        }
        assert!(!g.desk.add(32.));
        let start = if facing == Facing::Left {
            g.cat
                .schedule
                .timing()
                .clip(State::Turn)
                .for_posture(true)
                .duration[0] as f64
        } else {
            0.
        };
        let release_at = start + 1460. + 1840.;
        while g.cat.elapsed_ms < release_at {
            assert_eq!(g.desk.count(), BALLS);
            assert_eq!(g.desk.saved()[0], saved[0]);
            let b = g.desk.balls().next().unwrap();
            assert_eq!(b.seed(), seed);
            assert!(!g.desk.grab([b.x, b.center_y()], 0.));
            assert_eq!(g.cat.drawing.ball_layer().unwrap().0, 0);
            assert_eq!(
                [b.x, b.center_y()],
                g.cat.drawing.world(g.cat.drawing.contact.socket.unwrap())
            );
            assert!(!g.desk.take_saved());
            g.step();
        }
        assert_eq!(g.desk.grasp_id(), None);
        assert!(g.cat.drawing.ball_layer().is_none());
        let anchor_x = f64::from(g.cat.drawing.uniforms.anchor[0]);
        let release_x = g.desk.balls().next().unwrap().x;
        let sign = facing.sign();
        assert!(
            sign * (release_x - anchor_x) > 0.,
            "{fps} {facing:?} released behind cat: release_x={release_x} anchor_x={anchor_x}"
        );
        // Playful forward kick keeps flying cleanly in +facing without startling the cat.
        let mut startled = false;
        for _ in 0..fps {
            startled |= g.step() == State::Startled;
        }
        assert!(
            !startled,
            "{fps} {facing:?} cat startled by its own hug kick"
        );
        let landed_x = g.desk.balls().next().unwrap().x;
        assert!(
            sign * (landed_x - release_x) > 8.,
            "{fps} {facing:?} ball froze instead of kicking forward: release_x={release_x} landed_x={landed_x}"
        );
        assert_ne!(g.desk.saved()[0].x, saved[0].x);
        assert_eq!(g.desk.count(), BALLS);
    }
}

#[test]
fn interrupt_release_drops_ball_with_zero_horizontal_velocity() {
    for (fps, facing) in cases() {
        let mut g = Game::hug(fps, facing);
        let x_before = g.desk.balls().next().unwrap().x;
        g.snow.set_reduce_motion(true);
        g.step();
        assert_eq!(g.desk.grasp_id(), None);
        for _ in 0..fps {
            g.step();
        }
        let x_after = g.desk.balls().next().unwrap().x;
        assert!(
            (x_after - x_before).abs() < 1e-6,
            "{fps} {facing:?} interrupt imparted horizontal kick: {x_before} -> {x_after}"
        );
    }
}

#[test]
fn deletion_and_interrupts_never_recreate_the_ball() {
    for (fps, facing) in cases() {
        for delete in [false, true] {
            let mut g = Game::hug(fps, facing);
            if delete {
                g.desk.clear();
            } else {
                g.snow.set_reduce_motion(true);
            }
            g.step();
            assert_eq!(g.desk.grasp_id(), None);
            for _ in 0..3 * fps {
                g.step();
            }
            assert_eq!(g.desk.count(), usize::from(!delete));
        }
    }
}

#[test]
fn fast_horizontal_and_rising_throws_startle_a_sleeping_cat_once() {
    for (fps, facing) in cases() {
        for vy in [0., -240.] {
            let mut g = Game::new(
                fps,
                CatTiming {
                    sit_to_loaf: [1; 2],
                    loaf_to_lie_down: [1; 2],
                    ..CatTiming::default()
                },
            );
            g.face(facing);
            for _ in 0..3 * fps {
                g.step();
            }
            assert_eq!(g.cat.state, State::Sleep);
            let anchor = g.cat.drawing.uniforms.anchor[0];
            g.throw(55. * facing.sign(), 10., -1400. * facing.sign(), vy);
            let mut starts = 0;
            for _ in 0..2 * fps {
                let previous = g.cat.state;
                if g.step() == State::Startled && previous != State::Startled {
                    starts += 1;
                }
            }
            assert_eq!(starts, 1, "{fps} {vy}");
            assert_eq!(
                g.cat.drawing.uniforms.anchor[0],
                anchor - 5. * facing.sign() as f32
            );
        }
    }
}

#[test]
fn covered_grabbed_and_stacked_balls_cannot_be_targets() {
    let mut g = Game::new(30, CatTiming::default());
    g.throw(42., 8., -150., 0.);
    let wall = Window {
        id: 1,
        frame: Rect::new(0., 0., 576., 324.),
        seen: 0.,
    };
    let view = View {
        windows: &[],
        dock: None,
        fade: None,
    };
    assert_eq!(
        g.desk
            .play_balls(View {
                windows: &[wall],
                ..view
            })
            .count(),
        0
    );
    let b = g.desk.balls().next().unwrap();
    assert!(g.desk.grab([b.x, b.center_y()], 0.));
    assert_eq!(g.desk.play_balls(view).count(), 0);
    let stack = Desk::new(
        576.,
        324.,
        &[Saved {
            x: 210.,
            radii: vec![10., 8.],
        }],
    );
    assert_eq!(stack.play_balls(view).count(), 0);
}

#[test]
fn left_paws_and_spine_use_the_same_snow_columns_as_the_pose() {
    let mut g = Game::new(30, CatTiming::default());
    g.face(Facing::Left);
    let f = g.cat.step_at(
        &g.snow,
        None,
        (&Visit::default(), &Plow::default()),
        g.cat.elapsed_ms as u64,
        &[],
        CLEAR,
    );
    let f = Frame {
        state: State::Stand,
        stage: Stage::Clip,
        ..f
    };
    let pose = art::sample(&f, 0.).unwrap();
    let mut drawing = Drawing::default();
    drawing.update(&f, 324.);
    let u = &drawing.uniforms;
    let mut bed = Bed::default();
    let mut load = 0.;
    for (i, [x, _]) in pose.contacts().enumerate() {
        assert_eq!(u.paws[i], x);
        if x > 20. {
            load += u.weights[i];
        }
    }
    assert!(load > 0.);
    let start = ((u.anchor[0] + 20.) / COL_W) as usize;
    bed.rows[0][start..].fill(16 * crate::FIXED as u32);
    drawing.ground(&bed, &g.snow);
    let lift = 16. * 0.7 * load;
    assert!(
        (drawing.contact.lift - lift).abs() < 0.01,
        "{} vs {lift}",
        drawing.contact.lift
    );
    for (spine, [x, y]) in drawing.contact.spine.into_iter().zip(pose.sockets("spine")) {
        let [u, v] = drawing.world(spine);
        assert!((u - f.x - f64::from(x)).abs() < 0.001);
        assert!((v - f64::from(324. + y - lift)).abs() < 0.001);
    }
}

impl Game {
    fn press(&mut self) -> [f64; 2] {
        let target = self
            .cat
            .hit_target(&self.snow, &[], &Visit::default(), &Plow::default(), None)
            .unwrap();
        let head = target.parts()[0].center;
        self.desk.set_cat(Some(target));
        assert!(self.desk.grab(head, self.cat.elapsed_ms / 1000.));
        assert!(self.desk.holding_cat());
        [head[0] - target.anchor[0], head[1] - target.anchor[1]]
    }

    fn drag(&mut self, offset: [f64; 2], x: f64, y: f64) {
        self.desk
            .drag([x + offset[0], y + offset[1]], self.cat.elapsed_ms / 1000.);
    }

    fn settle(&mut self) {
        assert_eq!(self.cat.state, State::Land);
        assert_eq!(self.cat.drawing.uniforms.from_slot, crate::SLOTS as u32);
        let timing = self.cat.schedule.timing();
        let mode = self.snow.reduce_motion as usize;
        let timeout = CatTiming::fall_ms(f64::from(self.snow.params().screen[1]))
            + timing.clip(State::Land).duration[mode]
            + timing.stand_hold[1]
            + timing.clip(State::StandToSit).duration[mode];
        let end = self.cat.elapsed_ms + timeout as f64;
        let mut stood = false;
        while self.cat.elapsed_ms < end {
            let state = self.step();
            stood |= state == State::Stand;
            if state == State::Sit {
                assert!(stood);
                return;
            }
        }
        panic!("never settled");
    }
}

#[test]
fn petting_awake_and_asleep_cat() {
    let mut awake = Game::new(
        30,
        CatTiming {
            loaf_percent: 0,
            ..CatTiming::default()
        },
    );
    awake.step();
    awake.press();
    awake.desk.release(0.1);
    assert_eq!(awake.step(), State::Petted);
    for _ in 0..80 {
        awake.step();
    }
    assert_eq!(awake.cat.state, State::Sit);

    let mut sleepy = Game::new(
        30,
        CatTiming {
            sit_to_loaf: [1; 2],
            loaf_to_lie_down: [1; 2],
            sleep_to_wake: [60_000; 2],
            rise_percent: 0,
            stroll_percent: 0,
            ..CatTiming::default()
        },
    );
    for _ in 0..200 {
        if sleepy.step() == State::Sleep {
            break;
        }
    }
    assert_eq!(sleepy.cat.state, State::Sleep);
    sleepy.press();
    sleepy.desk.release(2.);
    assert_eq!(sleepy.step(), State::Sleep);
    assert!(sleepy.cat.petting, "sleep-sigh");
}

#[test]
fn carry_pendulum_swing_reduce_motion_and_damping() {
    for reduced in [false, true] {
        let mut g = Game::new(30, CatTiming::default());
        g.snow.set_reduce_motion(reduced);
        g.step();
        let offset = g.press();
        let mut peak = 0_f64;
        for i in 0..30 {
            g.drag(offset, 110. + 40. * i as f64, 90.);
            let state = g.step();
            if i == 0 {
                assert_eq!(state, State::Carried);
                assert_eq!(g.cat.drawing.uniforms.slot, crate::SLOTS as u32);
            }
            if state == State::Dangle {
                peak = peak.max(g.cat.pendulum.angle_deg().abs());
            }
        }
        let limit = if reduced { 4. } else { 12. };
        assert!(peak > limit * 0.5 && peak <= limit);
        for _ in 0..120 {
            g.step();
            if reduced {
                assert!(g.cat.pendulum.angle_deg() >= -0.02);
            }
        }
        assert!(g.cat.pendulum.angle_deg().abs() < 0.05);
    }
}

#[test]
fn early_release_during_carried_and_same_frame_drop() {
    for instant in [false, true] {
        let mut g = Game::new(30, CatTiming::default());
        g.step();
        let offset = g.press();
        g.drag(offset, 130., 90.);
        if !instant {
            assert_eq!(g.step(), State::Carried);
        }
        g.desk.release(0.1);
        assert_eq!(g.step(), State::Land);
        assert_eq!(g.cat.drawing.uniforms.anchor, [130., 90.]);
        let start = g.cat.elapsed_ms;
        let fall = CatTiming::fall_ms(324. - 90.) as f64;
        while g.cat.elapsed_ms - start < fall {
            assert_eq!(g.step(), State::Land);
            let t = ((g.cat.elapsed_ms - start) / fall).min(1.);
            let expected = 90. + (324. - 90.) * t * t;
            assert!((f64::from(g.cat.drawing.uniforms.anchor[1]) - expected).abs() < 1.);
        }
        g.settle();
        assert_eq!(g.cat.drawing.uniforms.slot, 0);
    }
}

#[test]
fn drop_lands_on_hostable_dock_or_floor_and_clamps_off_screen() {
    for (x, base, slot) in [(144., [188., 260.], DOCK), (-200., [48., 324.], 0)] {
        let mut g = Game::new(30, CatTiming::default());
        g.snow.set_dock(Some(Rect::new(140., 260., 160., 64.)));
        g.step();
        let offset = g.press();
        g.drag(offset, x, 60.);
        assert_eq!(g.step(), State::Carried);
        assert!(g.cat.drawing.uniforms.anchor[0] >= 48.);
        g.desk.release(0.1);
        g.step();
        g.settle();
        assert_eq!(g.cat.drawing.uniforms.slot, slot as u32);
        assert_eq!(g.cat.drawing.uniforms.anchor, base);
    }
}

#[test]
fn cancel_carry_drops_to_nearest_support() {
    let mut g = Game::new(30, CatTiming::default());
    g.snow.set_dock(Some(Rect::new(48., 260., 160., 64.)));
    g.step();
    let offset = g.press();
    g.drag(offset, 130., 200.);
    assert_eq!(g.step(), State::Carried);
    assert!(g.desk.cancel_cat());
    assert!(!g.desk.holding());
    g.step();
    assert_eq!(g.cat.drawing.uniforms.anchor[1], 200.);
    g.settle();
    assert_eq!(g.cat.drawing.uniforms.slot, DOCK as u32);
    assert_eq!(g.cat.drawing.uniforms.anchor, [130., 260.]);
}

#[test]
fn left_and_right_hits_follow_the_pose_and_swing_about_its_own_grip() {
    for facing in [Facing::Left, Facing::Right] {
        let mut g = Game::new(30, CatTiming::default());
        g.face(facing);
        g.step();
        let offset = g.press();
        assert!(offset[0] * facing.sign() > 0., "{facing:?} {offset:?}");
        for i in 0..56 {
            g.drag(offset, 120. + 6. * i as f64, 96.);
            g.step();
        }
        assert_eq!(g.cat.state, State::Dangle);
        assert_eq!(g.cat.drawing.uniforms.anchor, [450., 96.]);
        let angle = g.cat.pendulum.angle_deg() as f32;
        assert!(angle > 1.);
        let time = g.cat.elapsed_ms as u64;
        let frame = g.cat.schedule.update(
            time,
            Input {
                idle: None,
                reduced: false,
                surface: Surface {
                    floor: [0., 576.],
                    dock: None,
                    turn_margin: art::REACH,
                },
            },
            &[],
        );
        assert_eq!(frame.facing, facing);
        let pose = art::sample(&frame, 0.).unwrap();
        let grip = pose.sockets("carry").next().unwrap();
        let rotate = carry::Swing::new(&pose, angle);
        let mut probe = pose.parts()[0];
        probe.origin = grip;
        assert_eq!(rotate.part(probe).origin, grip);
        let chest = *pose.part("chest").unwrap();
        assert_ne!(rotate.part(chest).rotation, chest.rotation);
    }
}

#[test]
fn pet_press_and_carry_release_a_hug_and_block_play_and_impacts() {
    for (fps, facing) in cases() {
        for gesture in 0..3 {
            let mut g = Game::hug(fps, facing);
            g.throw(55. * facing.sign(), 10., -1400. * facing.sign(), 0.);
            let offset = g.press();
            match gesture {
                0 => g.desk.release(2.),
                1 => g.drag(offset, 240., 140.),
                _ => {}
            }
            for _ in 0..fps / 2 {
                let state = g.step();
                assert!(
                    match gesture {
                        0 => state == State::Petted,
                        1 => matches!(state, State::Carried | State::Dangle),
                        _ => state == State::Sit,
                    },
                    "{fps} {facing:?} {gesture} {state:?}"
                );
                assert!(g.cat.schedule.target().is_none());
                assert!(g.cat.schedule.impact().is_none());
                assert!(g.desk.grasp_id().is_none());
                assert!(g.cat.drawing.ball_layer().is_none());
                assert_eq!(g.desk.count(), 2);
            }
        }
    }
}

#[test]
fn bed_is_only_requested_for_play_hover_holds_and_landing() {
    let mut g = Game::new(30, CatTiming::default());
    g.step();
    assert!(!g.cat.wants_bed());
    g.snow.set_pointer(0., [500., 90.]);
    g.step();
    assert!(!g.cat.wants_bed());
    let [x, y] = g.cat.drawing.uniforms.anchor.map(f64::from);
    g.snow.set_pointer(0.1, [x, y - 35.]);
    g.step();
    assert!(g.cat.wants_bed());
    let offset = g.press();
    g.step();
    assert!(g.cat.wants_bed());
    g.drag(offset, 160., 130.);
    g.step();
    assert!(g.cat.wants_bed());
    g.desk.release(0.3);
    g.step();
    assert!(g.cat.wants_bed());
    g.settle();
    assert!(!g.cat.wants_bed());
    g.throw(42., 8., -150., 0.);
    g.step();
    assert!(g.cat.wants_bed());
    for _ in 0..120 {
        g.step();
    }
    assert!(!g.cat.wants_bed(), "settled balls");
}

#[test]
fn cancelled_drag_lands_on_resume_but_does_not_move_a_new_resident() {
    for replace in [false, true] {
        let mut g = Game::new(30, CatTiming::default());
        g.step();
        let original = g.cat.drawing.uniforms.anchor;
        let offset = g.press();
        g.drag(offset, 350., 120.);
        assert_eq!(g.step(), State::Carried);
        assert!(g.desk.cancel_cat());
        let now = g.cat.elapsed_ms;
        g.cat.freeze(&mut g.desk);
        assert_eq!(g.cat.elapsed_ms, now);
        assert!(!g.cat.wants_bed());
        if replace {
            g.cat = Cat::new(17, &g.snow, CatTiming::default());
            assert_eq!(g.step(), State::Sit);
            assert_eq!(g.cat.drawing.uniforms.anchor, original);
        } else {
            assert_eq!(g.step(), State::Land);
            g.settle();
            assert_eq!(g.cat.drawing.uniforms.anchor, [350., 324.]);
        }
        assert!(g.desk.take_cat_command().is_none());
    }
}

#[test]
fn snow_lift_is_shared_by_hits_contacts_and_the_blend_from_air() {
    let mut g = Game::new(30, CatTiming::default());
    g.face(Facing::Left);
    g.step();
    let rows = [[18 * crate::FIXED as u32; COLS], [0; COLS]];
    g.cat.set_bed(&rows, g.snow.params().into());
    g.cat.drawing.ground(&g.cat.bed, &g.snow);
    let target = g
        .cat
        .hit_target(&g.snow, &[], &Visit::default(), &Plow::default(), None)
        .unwrap();
    assert_eq!(target.anchor, g.cat.drawing.world([0.; 2]));
    let lift = g.cat.drawing.contact.lift;
    assert!((lift - 12.6).abs() < 0.01);
    let u = &mut g.cat.drawing.uniforms;
    u.from_slot = crate::SLOTS as u32;
    for t in [0., 0.25, 0.5, 1.] {
        u.land_t = t;
        assert_eq!(g.cat.bed.cat_lift(u, &g.snow), t * lift);
    }
    u.slot = u.from_slot;
    assert_eq!(g.cat.bed.cat_lift(u, &g.snow), 0.);
}

#[test]
fn dragging_to_the_surface_ends_the_hold_before_mouse_up() {
    for reduced in [false, true] {
        for dock in [None, Some(Rect::new(56., 260., 272., 64.))] {
            let mut g = Game::new(30, CatTiming::default());
            g.snow.set_reduce_motion(reduced);
            g.snow.set_dock(dock);
            let y = dock.map_or(324., |d| d.y);
            g.step();
            let offset = g.press();
            g.drag(offset, 192., y - 50.);
            assert_eq!(g.step(), State::Carried);
            for _ in 0..(g.cat.schedule.timing().clip(State::Carried).duration[reduced as usize]
                * 30)
                .div_ceil(1000)
                + 1
            {
                g.step();
            }
            assert_eq!(g.cat.state, State::Dangle);
            g.drag(offset, 192., y);
            assert_eq!(g.step(), State::Land);
            assert!(!g.desk.holding());
            let anchor = [192., y as f32];
            assert_eq!(g.cat.drawing.uniforms.anchor, anchor);
            g.drag(offset, 320., y - 70.);
            g.desk.release(g.cat.elapsed_ms / 1000.);
            assert!(g.desk.take_cat_command().is_none());
            g.settle();
            assert_eq!(g.cat.drawing.uniforms.anchor, anchor);
        }
    }
}

#[test]
fn fresh_snow_stops_a_low_drag_above_the_bare_floor() {
    let mut g = Game::new(30, CatTiming::default());
    g.step();
    let offset = g.press();
    g.drag(offset, 192., 220.);
    assert_eq!(g.step(), State::Carried);
    g.cat.set_bed(
        &[[12 * crate::FIXED as u32; COLS], [0; COLS]],
        g.snow.params().into(),
    );
    g.drag(offset, 192., 313.);
    assert_eq!(g.step(), State::Land);
    assert!(!g.desk.holding());
}

#[test]
fn a_paw_can_touch_a_drift_before_the_center_reaches_it() {
    let mut g = Game::new(30, CatTiming::default());
    g.step();
    let offset = g.press();
    let x = 192.;
    g.drag(offset, x, 220.);
    assert_eq!(g.step(), State::Carried);
    let [dx, dy] = g
        .cat
        .drawing
        .carried_paws
        .iter()
        .flatten()
        .copied()
        .find(|[dx, dy]| dx.abs() > 4. * COL_W && dy.abs() < 2.)
        .unwrap();
    let mut rows = [[0; COLS]; 2];
    let col = ((x as f32 + dx) / COL_W) as usize;
    rows[0][col - 2..=col + 2].fill(12 * crate::FIXED as u32);
    g.cat.set_bed(&rows, g.snow.params().into());
    g.drag(offset, x, 313. - f64::from(dy));
    assert_eq!(g.step(), State::Land);
    assert!(!g.desk.holding());
}

fn dusting_game(fps: usize) -> Game {
    let mut timing = CatTiming {
        sit_to_loaf: [180_000; 2],
        ..CatTiming::default()
    };
    for b in &mut timing.beats {
        b.states = &[];
        b.working_states = &[];
    }
    let mut g = Game::new(fps, timing);
    g.snow
        .set_density(DENSITIES[effects_core::DEFAULT_DENSITY].1);
    g.step();
    g
}

#[test]
fn dusting_tracks_the_live_count_without_resampling_a_held_pose() {
    for fps in RATES {
        for (preset, power, seconds) in [(1, 1., 60), (2, 1., 30), (2, 0.5, 60), (1, 0.5, 120)] {
            let mut g = dusting_game(fps);
            g.snow.set_density(DENSITIES[preset].1);
            g.snow.set_power_scale(power);
            let n = fps * seconds;
            for i in 1..=n + fps {
                assert_eq!(g.step(), State::Sit);
                let fraction = i.min(n) as f32 / n as f32;
                assert_eq!(g.cat.drawing.samples, 1);
                assert!((g.cat.drawing.uniforms.dusting - fraction).abs() < 0.0001);
                assert!(!g.cat.wants_bed());
            }
        }
    }
}

#[test]
fn either_patch_under_a_window_no_snow_and_pause_stop_the_clock() {
    let mut g = dusting_game(30);
    for _ in 0..225 {
        g.step();
    }
    assert_eq!(g.cat.dusting.fraction(), 0.125);
    let amount = g.cat.dusting.amount;
    let [x, y] = g.cat.drawing.uniforms.anchor.map(f64::from);
    for patch in g.cat.drawing.snow_bounds {
        let window = Window {
            id: 1,
            frame: Rect::new(x + patch.x, y + patch.y, patch.width, patch.height),
            seen: 0.,
        };
        for _ in 0..300 {
            g.tick(&[window], None);
        }
        assert_eq!(g.cat.dusting.amount, amount);
    }
    g.snow.set_power_scale(0.);
    for _ in 0..300 {
        g.step();
    }
    assert_eq!(g.cat.dusting.amount, amount);
    g.snow.set_power_scale(1.);
    for _ in 0..300 {
        g.cat.freeze(&mut g.desk);
        g.snow.step(&[], &[]);
    }
    assert_eq!(g.cat.dusting.amount, amount);
    g.tick(
        &[Window {
            id: 1,
            frame: Rect::new(x - 50., y - 2., 100., 2.),
            seen: 0.,
        }],
        None,
    );
    assert!(g.cat.dusting.fraction() > 0.125);
    assert!(g.cat.dusting.amount > amount);
}

#[test]
fn each_rest_pose_reports_only_the_crossing_and_walking_sheds_the_coat() {
    for state in [
        State::Sit,
        State::Loaf,
        State::SitFront,
        State::Sleep,
        State::Stand,
    ] {
        let mut g = dusting_game(30);
        g.cat.state = state;
        let start = g.cat.elapsed_ms as u64;
        let mut events = 0;
        for t in [1, 59_999, 60_000, 60_000, 60_001, 120_000] {
            if let Some(e) = g.cat.collect_snow(start + t, &g.snow, CLEAR) {
                assert!(matches!(e, Event::SnowAccumulated));
                assert_eq!(t, 60_000);
                events += 1;
            }
        }
        assert_eq!(events, 1);
        g.cat.state = State::Walk;
        g.cat.stage = Stage::Clip;
        for (ms, level) in [(1000, 6), (2000, 4), (3000, 2), (4000, 0)] {
            assert!(
                g.cat
                    .collect_snow(start + 120_000 + ms, &g.snow, CLEAR)
                    .is_none()
            );
            assert_eq!(g.cat.dusting.fraction(), level as f32 / 8.);
        }
    }
}

#[test]
fn a_full_coat_waits_for_quiet_then_clears_once_with_or_without_a_puff() {
    let idle = Some(IdleSample {
        idle_ms: 25_000,
        stale: false,
    });
    for reduced in [false, true] {
        let mut g = dusting_game(30);
        g.snow.set_reduce_motion(reduced);
        g.snow.set_density(DENSITIES[4].1);
        for _ in 0..300 {
            assert_eq!(g.step(), State::Sit);
            assert_eq!(g.cat.stage, Stage::Hold);
        }
        assert_eq!(g.cat.dusting.fraction(), 1.);
        g.snow.set_power_scale(0.);
        g.tick(&[], idle);
        let clearing = if reduced {
            (State::Sit, Stage::ClearSnow)
        } else {
            (State::Shake, Stage::Clip)
        };
        assert_eq!((g.cat.state, g.cat.stage), clearing);
        let mut puff = false;
        for _ in 0..60 {
            g.tick(&[], idle);
            puff |= g.cat.drawing.count() > art::PARTS;
        }
        assert_eq!(puff, !reduced);
        assert_eq!((g.cat.state, g.cat.stage), (State::Sit, Stage::Hold));
        assert_eq!(g.cat.dusting.amount, 0);
        assert_eq!(g.cat.drawing.uniforms.dusting, 0.);
    }
}

#[test]
fn pickup_drops_even_a_pending_full_coat() {
    let mut g = dusting_game(30);
    g.snow.set_density(DENSITIES[4].1);
    for _ in 0..230 {
        g.step();
    }
    assert_eq!(g.cat.dusting.fraction(), 1.);
    let offset = g.press();
    g.drag(offset, 130., 90.);
    g.desk.release(0.1);
    assert_eq!(g.step(), State::Land);
    assert_eq!(g.cat.dusting.amount, 0);
    g.snow.set_power_scale(0.);
    g.settle();
    assert_eq!(
        g.tick(
            &[],
            Some(IdleSample {
                idle_ms: 25_000,
                stale: false
            })
        ),
        State::Sit
    );
}
