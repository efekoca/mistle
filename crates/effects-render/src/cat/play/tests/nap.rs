//! Naps in the Cozy Box.
use super::{
    escape::{DOCK_RECT, SCREEN, SHRUNK_DOCK, Scene, pass},
    *,
};
use State::*;
use effects_core::cat::SEAT;

const BOX: f64 = 1000.;
const SNOW: [[u32; COLS]; 2] = [[10 * crate::FIXED as u32; COLS]; 2];
const DOCKS: [Option<Rect>; 2] = [None, Some(DOCK_RECT)];
const IDLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 40_000,
    stale: false,
});
const NAP: [State; 12] = [
    Peer, Hop, Settle, Sit, Loaf, LieDown, Sleep, WakeUp, Yawn, HopOut, Stand, Stretch,
];

/// Goes to bed early, sleeps for a moment and always gets up again.
pub(super) fn drowsy() -> CatTiming {
    let mut timing = CatTiming {
        sit_to_loaf: [300; 2],
        loaf_to_lie_down: [300; 2],
        sleep_to_wake: [2000; 2],
        rise_percent: 100,
        stroll_percent: 0,
        ..Default::default()
    };
    for beat in &mut timing.beats {
        (beat.states, beat.working_states) = (&[], &[]);
    }
    timing
}

impl Scene {
    fn drowsy(facing: Facing, fps: usize, x: f64, dock: Option<Rect>) -> Self {
        Self::napping(facing, fps, x, dock, drowsy)
    }

    fn napping(
        facing: Facing,
        fps: usize,
        x: f64,
        dock: Option<Rect>,
        timing: fn() -> CatTiming,
    ) -> Self {
        let mut scene = Self::facing(facing, fps, x, dock, timing);
        scene.g.desk.set_cozy_box(true);
        scene.step();
        scene.put_box([BOX, 700.]);
        scene.idle = IDLE;
        scene
    }

    /// A cat in the box, in that part of her first nap.
    fn boxed(fps: usize, dock: Option<Rect>, state: State) -> Self {
        let mut scene = Self::drowsy(Facing::Right, fps, 828., dock);
        scene.until(Settle);
        scene.until(state);
        scene
    }

    fn put_box(&mut self, to: [f64; 2]) {
        self.hold_box(to);
        self.g.desk.release(1.);
        while self.g.desk.resting_cozy_box().is_none() {
            self.step();
        }
    }

    fn hold_box(&mut self, [x, y]: [f64; 2]) {
        let desk = &mut self.g.desk;
        let [from, foot] = desk.cozy_box_base().unwrap();
        assert!(desk.grab([from, foot - 15.], 0.) && desk.dragging_cozy_box());
        desk.drag([x, y - 15.], 0.1);
    }

    /// The scene moves on with 10 pt of snow everywhere.
    fn snowy_step(&mut self) -> State {
        self.g.cat.set_bed(&SNOW, (&self.g.snow).into());
        self.step()
    }

    /// Where she is drawn.
    fn at(&self) -> [f64; 2] {
        let cat = &self.g.cat;
        let u = &cat.drawing.uniforms;
        let [x, y] = u.anchor.map(f64::from);
        [x, y - f64::from(cat.bed.cat_lift(u, &self.g.snow))]
    }

    fn seat(&self) -> [f64; 2] {
        let [x, y] = self.g.desk.cozy_box_base().unwrap();
        [x + SEAT[0], y - SEAT[1]]
    }

    fn in_box(&self) -> bool {
        let cat = &self.g.cat;
        let seated = cat.behind_box() && !matches!(cat.state, Hop | HopOut | Land);
        assert!(!seated || distance(self.at(), self.seat()) < 1e-3);
        seated
    }
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[test]
fn the_lane_end_of_a_leap_moves_with_the_dock() {
    for (state, frames) in [(Hop, 37), (HopOut, 75)] {
        for height in [145., 40., 0.] {
            let mut s = Scene::drowsy(Facing::Right, 30, 828., Some(DOCK_RECT));
            s.until(state);
            for _ in 0..frames {
                s.step();
            }
            let dock = Rect::new(DOCK_RECT.x, SCREEN[1] - height, DOCK_RECT.width, height);
            s.g.snow.set_dock((height > 0.).then_some(dock));
            let mut at = s.at();
            for _ in 0..30 {
                s.step();
                let next = s.at();
                assert!(
                    distance(at, next) < 27.,
                    "{state:?} {height} {at:?} -> {next:?}"
                );
                at = next;
            }
        }
    }
}

#[test]
fn a_dock_that_an_opened_app_lowers_a_little_keeps_the_box_in_her_reach() {
    for state in [Loaf, Walk, Peer] {
        let mut s = Scene::drowsy(Facing::Right, 30, 700., Some(DOCK_RECT));
        s.until(state);
        s.g.snow.set_dock(Some(SHRUNK_DOCK));
        s.until(Settle);
        assert_eq!(s.seat()[1], SHRUNK_DOCK.y - SEAT[1]);
    }
}

#[test]
fn moving_the_box_between_frames_keeps_the_leap_on_screen() {
    for steps in [73, 30] {
        let mut s = Scene::boxed(30, None, HopOut);
        for _ in 0..steps {
            s.step();
        }
        s.hold_box([SCREEN[0] - 46., SCREEN[1]]);
        s.g.desk.release(1.);
        for _ in 0..150 {
            let state = s.step();
            let [x, y] = s.at();
            assert!(x <= SCREEN[0], "at {steps} frames in {state:?} {x} {y}");
        }
    }
}

#[test]
fn a_narrower_display_during_hop_out_keeps_the_landing_on_screen() {
    for steps in [0, 60, 74, 78, 90] {
        let mut s = Scene::boxed(30, None, HopOut);
        for _ in 0..steps {
            s.step();
        }
        let width = 756.;
        s.g.cat.rebind_display(SCREEN[0], width);
        s.g.snow = Snow::new(width as f32, SCREEN[1] as f32, DENSITIES[0].1, 30.);
        s.g.desk.fit(width, SCREEN[1]);
        for _ in 0..200 {
            let state = s.step();
            let [x, y] = s.at();
            assert!(x <= width, "at {steps} frames in {state:?} {x} {y}");
        }
    }
}

#[test]
fn a_nap_in_the_box_is_one_smooth_movement() {
    let starts = [
        (828., Facing::Right),
        (1120., Facing::Left),
        (600., Facing::Left),
    ];
    for (i, fps) in RATES.into_iter().enumerate() {
        let (dock, (x, facing)) = (DOCKS[i % 2], starts[i % 3]);
        let mut s = Scene::drowsy(facing, fps, x, dock);
        let lane = dock.map_or(SCREEN[1], |d| d.y);
        s.snowy_step();
        let (mut last, mut sides, mut states) = (s.at(), vec![false], vec![Sit]);
        while !states.ends_with(&NAP) {
            let state = s.snowy_step();
            if states.last() != Some(&state) {
                states.push(state);
                assert!(states.len() < 200, "{states:?}");
            }
            let now = s.at();
            let most = match state {
                Hop | HopOut => 420. / fps as f64,
                // The synthetic frames hold each pose of the walk for 34 ms.
                Start | Walk | Stop => 30. / fps.min(29) as f64,
                _ => 30. / fps as f64,
            };
            let moved = distance(now, last);
            assert!(
                moved < most + 0.25,
                "{state:?} moved {moved:.2} pt at {fps} fps"
            );
            last = now;
            let behind = s.g.cat.behind_box();
            if sides.last() != Some(&behind) {
                // All of her is over the rim as the front of the box changes sides with her.
                assert!(lane - now[1] > 30., "{state:?} {now:?}");
                sides.push(behind);
            }
            if s.in_box() {
                assert!(!s.g.snow.params().has_paw_prints());
                assert_eq!(s.g.cat.drawing.uniforms.dusting, 0.);
            }
        }
        assert_eq!(sides, [false, true, false]);
        assert_eq!(s.at()[0], BOX + 98.);
        assert!((lane - s.at()[1] - 7.).abs() < 0.1, "{}", s.at()[1]);
    }
}

#[test]
fn let_go_over_the_box_from_above_she_comes_down_in_it() {
    for (dock, reduced) in [(None, false), (Some(DOCK_RECT), false), (None, true)] {
        for (dx, height, inside) in [
            (0., 60., true),
            (-39., 90., true),
            (39., 300., true),
            // Beside it, and held in front of it.
            (-55., 90., false),
            (60., 90., false),
            (10., 30., false),
        ] {
            let mut s = Scene::drowsy(Facing::Right, 30, 800., dock);
            s.g.snow.set_reduce_motion(reduced);
            s.idle = None;
            let lane = dock.map_or(SCREEN[1], |d| d.y);
            let offset = s.g.press();
            // From the side at that height.
            for x in [840., 900., 960., BOX + dx] {
                s.g.drag(offset, x, lane - height);
                for _ in 0..20 {
                    s.snowy_step();
                }
                assert!(matches!(s.g.cat.state, Carried | Dangle));
            }
            assert_eq!(s.g.cat.behind_box(), inside, "{dx} {height}");
            s.g.desk.release(9.);
            let mut last = s.at();
            loop {
                let state = s.snowy_step();
                let now = s.at();
                assert!(distance(now, last) < 32., "{state:?} {last:?} -> {now:?}");
                assert_eq!(s.g.cat.behind_box(), inside, "{state:?}");
                last = now;
                if state == Sit {
                    break;
                }
            }
            assert_eq!(s.in_box(), inside);
            if !inside {
                assert!((last[0] - BOX - dx).abs() < 1e-3);
                assert!((lane - last[1] - 7.).abs() < 0.1);
            }
        }
    }
}

#[test]
fn a_quick_drop_from_the_floor_can_reach_the_box_on_the_dock() {
    let mut s = Scene::drowsy(Facing::Right, 30, 160., Some(DOCK_RECT));
    s.idle = None;
    let offset = s.g.press();
    s.g.drag(offset, BOX, 700.);
    s.g.desk.release(0.2);
    assert_eq!(s.step(), Land);
    assert!(s.g.cat.schedule.in_box());
}

#[test]
fn a_drop_beside_the_box_finds_the_window_even_between_frames() {
    let mut s = Scene::drowsy(Facing::Right, 30, 800., None);
    s.idle = None;
    s.windows.push(Window {
        id: 5,
        frame: Rect::new(800., 500., 400., 300.),
        seen: 0.,
    });
    let offset = s.g.press();
    s.g.drag(offset, BOX, 481.);
    s.until(Dangle);
    assert!(s.g.cat.behind_box());
    s.g.drag(offset, BOX - 60., 481.);
    s.g.desk.release(5.);
    s.step();
    assert!(s.g.cat.perch.is_some());
}

#[test]
fn she_can_be_lifted_out_of_the_box_in_any_part_of_the_nap() {
    for state in [Settle, Sit, Loaf, LieDown, Sleep, WakeUp, Yawn] {
        let mut s = Scene::boxed(30, Some(DOCK_RECT), state);
        s.idle = None;
        for _ in 0..8 {
            s.snowy_step();
        }
        let offset = s.g.press();
        let [x, y] = s.seat();
        let mut last = s.at();
        // Up over the rim and down on the Dock beside the box.
        for i in 0..40 {
            let t = f64::from(i) / 39.;
            s.g.drag(
                offset,
                x - 200. * t,
                y - 90. * (1. - (2. * t - 1.).powi(2)) - 40. * t,
            );
            s.snowy_step();
            let now = s.at();
            assert!(
                distance(now, last) < 24.,
                "{state:?} {i}: {last:?} -> {now:?}"
            );
            last = now;
        }
        assert!(!s.g.cat.behind_box() && matches!(s.g.cat.state, Carried | Dangle));
        s.g.desk.release(9.);
        s.until(Sit);
        assert_eq!(s.g.cat.drawing.uniforms.anchor[1], 916.);
    }
}

#[test]
fn a_click_on_the_front_of_the_box_does_not_reach_her() {
    for state in [Sit, Loaf, Sleep] {
        let mut s = Scene::boxed(30, None, state);
        s.step();
        let target = |s: &Scene| {
            let cat = &s.g.cat;
            cat.hit_target(&s.g.snow, &[], &Visit::default(), &Plow::default(), None)
        };
        let cat = target(&s).unwrap();
        let [x, y] = s.g.desk.cozy_box_base().unwrap();
        let [head, ..] = testing::parts(&s.g.cat, &cat);
        for (at, on_box) in [([x + 6., y - 12.], true), (head, false)] {
            s.g.desk.set_cat(Some(cat));
            assert!(s.g.desk.grab(at, 1.));
            assert_eq!(s.g.desk.dragging_cozy_box(), on_box, "{state:?} {at:?}");
            assert_eq!(s.g.desk.holding_cat(), !on_box);
            s.g.desk.release(1.);
        }
    }
}

#[test]
fn she_goes_along_with_the_box() {
    for fps in [20, 60] {
        let mut s = Scene::boxed(fps, Some(DOCK_RECT), Sleep);
        let ride = |s: &mut Scene, frames: usize| {
            for _ in 0..frames {
                let state = s.snowy_step();
                assert!(s.in_box(), "{state:?} {:?} {:?}", s.at(), s.seat());
                assert_eq!(s.g.cat.schedule.in_box(), s.g.cat.behind_box());
            }
        };
        // In the hand, through the air and down on the Dock again.
        for i in 0..fps {
            let t = i as f64 / fps as f64;
            let [x, y] = [BOX - 300. * t, 916. - 200. * (1. - (2. * t - 1.).powi(2))];
            if i == 0 {
                s.hold_box([x, y]);
            } else {
                s.g.desk.drag([x, y - 15.], 0.1 + t);
            }
            ride(&mut s, 1);
            assert!(
                !s.g.desk
                    .cozy_box_front(ObjectLayer::Moving, s.g.cat.behind_box())
            );
        }
        s.g.desk.drag([700., 700.], 2.);
        s.g.desk.release(2.);
        ride(&mut s, fps);
        assert_eq!(s.seat()[1], 916. - SEAT[1]);
        // The Dock goes and comes back, higher than before and somewhere else.
        for dock in [
            None,
            Some(Rect::new(340., 886., 832., 96.)),
            Some(Rect::new(440., 916., 632., 66.)),
            Some(Rect::new(820., 916., 632., 66.)),
        ] {
            s.g.snow.set_dock(dock);
            ride(&mut s, fps + fps / 4);
            let over = dock.is_some_and(|d| (d.x..d.x + d.width).contains(&s.seat()[0]));
            let lane = dock.filter(|_| over).map_or(SCREEN[1], |d| d.y);
            assert_eq!(s.seat()[1], lane - SEAT[1], "{dock:?}");
        }
        // And out of it as if nothing had been.
        let mut last = s.at();
        while s.g.cat.state != Stretch {
            let state = s.snowy_step();
            assert!(distance(s.at(), last) < 420. / fps as f64, "{state:?}");
            assert!(!matches!(state, Land | Startled));
            last = s.at();
        }
    }
}

#[test]
fn the_hand_can_take_the_box_at_any_moment_of_a_leap() {
    let fps = 60;
    // Milliseconds into it, and whether she is in the box in the end.
    for (i, (state, ms, inside)) in [
        (Hop, 300, false),
        (Hop, 1030, false),
        (Hop, 1100, true),
        (Hop, 1450, true),
        (Hop, 1700, true),
        (HopOut, 300, true),
        (HopOut, 2250, true),
        (HopOut, 2350, false),
        (HopOut, 2600, false),
        (Alarm, 300, true),
        (Dash, 100, true),
        (Dash, 250, false),
        (Dash, 450, false),
    ]
    .into_iter()
    .enumerate()
    {
        let dock = DOCKS[i % 2];
        let lane = dock.map_or(SCREEN[1], |d| d.y);
        let mut s = Scene::drowsy(Facing::Right, fps, 828., dock);
        if matches!(state, Alarm | Dash) {
            s.until(Settle);
            s.until(Sleep);
            s.tree([1282., 982.]);
            s.start();
        } else {
            s.until(Hop);
        }
        s.until(state);
        for _ in 0..ms * fps / 1000 {
            s.snowy_step();
        }
        assert_eq!(s.g.cat.state, state, "{ms}");
        let mut last = s.at();
        // Up and away with it at 1,000 pt/s, or let go of again right after that.
        let held = if i % 3 == 0 { 6 } else { 90 };
        for i in 0..90 {
            let t = i.min(24) as f64 / fps as f64;
            let to = [BOX - 600. * t, lane - 800. * t];
            match i {
                0 => s.hold_box(to),
                _ if i < held => s.g.desk.drag([to[0], to[1] - 15.], 1. + t),
                _ if i == held => s.g.desk.release(1. + t),
                _ => {}
            }
            let now_state = s.snowy_step();
            let now = s.at();
            // Hers is the speed of the leap, the hand's and that of the falling box.
            let moved = distance(now, last);
            assert!(
                moved < 1600. / fps as f64,
                "{state:?} {ms}: {now_state:?} {last:?} -> {now:?}"
            );
            last = now;
        }
        assert_eq!(s.g.cat.schedule.in_box(), inside, "{state:?} {ms}");
        if inside {
            assert!(distance(last, s.seat()) < 1e-3, "{state:?} {ms}");
        } else if state != Dash {
            assert!((lane - last[1] - 7.).abs() < 0.1, "{state:?} {ms} {last:?}");
        }
    }
}

#[test]
fn without_the_box_she_comes_down_on_the_ground() {
    // Milliseconds into that part of the nap. Hers is the air in the leaps.
    for (i, (state, ms)) in [
        (Hop, 900),
        (Hop, 1300),
        (Hop, 1700),
        (Settle, 100),
        (Sit, 0),
        (Sleep, 900),
        (HopOut, 1000),
        (HopOut, 2500),
        (HopOut, 2900),
    ]
    .into_iter()
    .enumerate()
    {
        let dock = DOCKS[i % 2];
        let mut s = Scene::drowsy(Facing::Right, 30, 828., dock);
        s.until(Hop);
        s.until(state);
        for _ in 0..ms * 30 / 1000 {
            s.snowy_step();
        }
        assert_eq!(s.g.cat.state, state);
        let mut last = s.at();
        s.g.desk.set_cozy_box(false);
        s.idle = None;
        while s.g.cat.state != Sit || s.g.cat.behind_box() {
            let state = s.snowy_step();
            let now = s.at();
            assert!(distance(now, last) < 14., "{state:?} {last:?} -> {now:?}");
            assert!(!s.g.cat.behind_box());
            last = now;
        }
        let lane = dock.map_or(SCREEN[1], |d| d.y);
        assert!((lane - last[1] - 7.).abs() < 0.1, "{state:?} {last:?}");
    }
}

#[test]
fn a_ball_rolls_past_the_box_but_one_thrown_at_her_makes_her_jump() {
    for side in [-1., 1.] {
        for (from, height, speed) in [(130., 8., 900.), (110., 52., 800.)] {
            let mut s = Scene::boxed(60, None, Sit);
            s.idle = None;
            let [x, y] = [s.seat()[0] + side * from, SCREEN[1] - height];
            let desk = &mut s.g.desk;
            desk.add(x);
            let ball = desk.balls().last().unwrap();
            assert!(desk.grab([ball.x, ball.y], 0.));
            desk.drag([x + side * speed * 0.07, y], 0.1);
            desk.drag([x, y], 0.17);
            desk.release(0.17);
            let mut states = vec![Sit];
            for _ in 0..240 {
                let state = s.step();
                assert!(s.in_box(), "{state:?}");
                if states.last() != Some(&state) {
                    states.push(state);
                }
            }
            let ball = s.g.desk.balls().last().unwrap().x - BOX;
            if height > 20. {
                assert_eq!(states, [Sit, Startled, Shake, Sit, Loaf]);
                // It bounced off her.
                assert!(ball * side > 25., "{ball}");
            } else {
                assert_eq!(states, [Sit]);
                assert!(ball.abs() < 20., "{ball}");
            }
        }
    }
}

#[test]
fn she_is_out_of_the_box_and_up_in_time_for_the_plow() {
    let parts = [
        (15, Sit),
        (20, Settle),
        (30, Loaf),
        (30, LieDown),
        (60, Sleep),
        (30, WakeUp),
        (120, Yawn),
    ];
    for (i, (fps, state)) in parts.into_iter().enumerate() {
        for dock in DOCKS {
            let mut s = Scene::boxed(fps, dock, state);
            s.tree([1282., 982.]);
            for _ in 0..i * fps / 7 {
                s.step();
            }
            let seen = pass(&mut s, fps);
            // Settling and yawning can come to an end before the plow is close.
            let heard = seen.iter().position(|&s| s == Alarm).unwrap();
            assert!(!seen[..heard].contains(&HopOut) && heard < 3, "{seen:?}");
            assert_eq!(seen[heard..heard + 5], [Alarm, Dash, Leap, Climb, Alight]);
            assert_eq!(s.at()[1], dock.map_or(SCREEN[1], |d| d.y));
            assert!(!s.g.cat.schedule.in_box());
        }
    }
}

#[test]
fn an_escape_cancelled_before_takeoff_keeps_her_in_the_box() {
    let mut s = Scene::boxed(30, None, Sleep);
    s.tree([1282., 982.]);
    s.start();
    s.until(Alarm);
    s.g.desk.set_tree(false, true);
    s.step();
    assert!(s.in_box());
}

#[test]
fn the_box_needs_room_for_a_run_even_with_an_edge_in_reach() {
    let mut s = Scene::boxed(30, None, Sleep);
    s.windows.push(Window {
        id: 5,
        frame: Rect::new(s.seat()[0] + 85., 500., 200., 482.),
        seen: 0.,
    });
    let seen = pass(&mut s, 30);
    assert!(seen.contains(&Climb), "{seen:?}");
}

#[test]
fn without_a_way_up_she_stays_in_the_box_as_the_plow_goes_by() {
    for (state, next) in [(Sit, Startled), (Loaf, Startled), (Sleep, WakeUp)] {
        let mut s = Scene::boxed(30, Some(DOCK_RECT), state);
        s.cover_side();
        s.start();
        let mut states = vec![state];
        while s.plow.running() {
            let state = s.step();
            assert!(s.in_box(), "{state:?}");
            if states.last() != Some(&state) {
                states.push(state);
            }
        }
        assert_eq!(states[..2], [state, next]);
    }
}

#[test]
fn hesper_passes_the_box_without_waking_her() {
    let timing = || CatTiming {
        sleep_to_wake: [60_000; 2],
        ..drowsy()
    };
    let mut s = Scene::napping(Facing::Right, 30, 828., Some(DOCK_RECT), timing);
    s.until(Sleep);
    s.visit.start(SCREEN, s.g.snow.dock(), &[]);
    assert!(s.in_box() && s.visit.running());
    while s.visit.running() {
        assert_eq!(s.step(), Sleep);
        assert!(s.visit.guest().is_none());
    }
}

mod crossing;
