use super::*;
use effects_core::{
    DENSITIES, ObjectLayer,
    cat::Ball,
    objects::{BALLS, Saved},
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
        let duration =
            self.cat.schedule.timing().clip(State::Turn).duration[self.snow.reduce_motion as usize];
        for (ms, event) in [(0, Event::BallNear(ball)), (1, Event::BallGone(ball.id))] {
            let f = self
                .cat
                .step_at(&self.snow, None, &visit, &plow, ms, &[event]);
            assert!(f.seated_turn);
        }
        let f = self
            .cat
            .step_at(&self.snow, None, &visit, &plow, duration, &[]);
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
        self.snow.step_objects_with_cat(
            &mut self.desk,
            ObjectLayer::Moving,
            &[],
            0.,
            Some(0),
            Some(Play {
                cat: &mut self.cat,
                idle: None,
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
fn real_ball_follows_the_grasp_and_releases_at_2200_ms_even_at_capacity() {
    for (fps, facing) in cases() {
        let mut g = Game::hug(fps, facing);
        let saved = g.desk.saved();
        let seed = g.desk.balls().next().unwrap().seed();
        for i in 1..BALLS {
            assert!(g.desk.add(300. + i as f64 * 10.));
        }
        assert!(!g.desk.add(32.));
        let start = if facing == Facing::Left { 320. } else { 0. };
        while g.cat.elapsed_ms < start + 3660. {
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
        for _ in 0..fps {
            g.step();
        }
        assert_ne!(g.desk.saved()[0].x, saved[0].x);
        assert_eq!(g.desk.count(), BALLS);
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
            for _ in 0..2 * fps {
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
        &Visit::default(),
        &Plow::default(),
        g.cat.elapsed_ms as u64,
        &[],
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
    bed.0[0][start..].fill(16 * crate::FIXED as u32);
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
