use super::*;
use effects_core::{
    DENSITIES, ObjectLayer,
    objects::{BALLS, Saved},
};

const RATES: [usize; 4] = [15, 20, 30, 60];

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

    fn hug(fps: usize) -> Self {
        let mut g = Self::new(
            fps,
            CatTiming {
                pounce_percent: 100,
                ..CatTiming::default()
            },
        );
        g.throw(66., 10., -150., -30.);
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
    for fps in RATES {
        for reduced in [false, true] {
            for miss in [false, true] {
                let mut g = Game::new(fps, CatTiming::default());
                g.snow.set_reduce_motion(reduced);
                g.throw(if miss { 62. } else { 42. }, 8., -150., 0.);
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
                    let right = i > 1 && b.x > last;
                    if right && !moving {
                        changes += 1;
                        let dt = i as f64 / fps as f64 - marker;
                        assert!(dt > 0. && dt <= 1. / fps as f64);
                        let expected = if reduced { 125. } else { 300. };
                        assert!(
                            (b.x - last - expected * dt).abs() < 0.001,
                            "{fps} {reduced} {dt} {}",
                            b.x - last
                        );
                        assert!(b.y < 316.);
                    }
                    moving = right;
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
    for fps in RATES {
        let mut g = Game::hug(fps);
        let saved = g.desk.saved();
        let seed = g.desk.balls().next().unwrap().seed();
        for i in 1..BALLS {
            assert!(g.desk.add(300. + i as f64 * 10.));
        }
        assert!(!g.desk.add(32.));
        while g.cat.elapsed_ms < 3660. {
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
    for fps in RATES {
        for delete in [false, true] {
            let mut g = Game::hug(fps);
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
    for fps in RATES {
        for vy in [0., -240.] {
            let mut g = Game::new(
                fps,
                CatTiming {
                    sit_to_loaf: [1; 2],
                    loaf_to_lie_down: [1; 2],
                    ..CatTiming::default()
                },
            );
            for _ in 0..2 * fps {
                g.step();
            }
            assert_eq!(g.cat.state, State::Sleep);
            g.throw(55., 10., -1400., vy);
            let mut starts = 0;
            for _ in 0..2 * fps {
                let previous = g.cat.state;
                if g.step() == State::Startled && previous != State::Startled {
                    starts += 1;
                }
            }
            assert_eq!(starts, 1, "{fps} {vy}");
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
