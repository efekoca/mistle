use super::*;
use crate::objects::{GRAVITY, LAND_ROLL, LAND_ROLL_MAX, NEW_RADIUS};

const DT: f64 = 1.0 / 60.0;

fn settle(desk: &mut Desk, dt: f64) {
    for _ in 0..1000 {
        if desk.step(dt) {
            return;
        }
    }
    panic!("still rolling");
}

fn flick(desk: &mut Desk, from: f64, speed: f64) {
    let y = 500.0 - NEW_RADIUS;
    assert!(desk.grab([from, y], 0.0));
    desk.drag([from + speed * 0.02, y], 0.02);
    desk.drag([from + speed * 0.05, y], 0.05);
    desk.release(0.05);
    desk.take_scoop();
}

#[test]
fn rolling_is_exact_at_any_step() {
    for speed in [8.0, 120.0, 600.0, 1500.0] {
        let (whole, left) = roll_for(speed, 0.1);
        let (mut x, mut v) = (0.0, speed);
        for _ in 0..10 {
            let (d, next) = roll_for(v, 0.01);
            x += d;
            v = next;
        }
        assert!((x - whole).abs() < 1e-9 && (v - left).abs() < 1e-9);
        let half = roll_time(speed, whole * 0.5);
        assert!((roll_for(speed, half).0 - whole * 0.5).abs() < 1e-9);
        let (full, stopped) = roll_for(speed, 10.0);
        assert_eq!(stopped, 0.0);
        let expected = (1.0 + PLOUGH * speed * speed / DRAG).ln() / (2.0 * PLOUGH);
        assert!((full - expected).abs() < 1e-6, "{speed}: {full}");
    }
}

#[test]
fn a_released_ball_starts_at_the_hands_speed_and_stops_in_the_snow() {
    let mut last = 0.0;
    for speed in [60.0, 300.0, 900.0, 1500.0] {
        for dt in [1.0 / 15.0, 1.0 / 30.0, 1.0 / 60.0] {
            let mut desk = Desk::new(1000.0, 500.0, &[]);
            assert!(desk.add(200.0));
            flick(&mut desk, 200.0, speed);
            let start = desk.balls().next().unwrap();
            // The first instants cover as much ground as the hand did.
            desk.step(0.001);
            let first = desk.balls().next().unwrap().x - start.x;
            assert!(
                (first / 0.001 - speed).abs() < 0.03 * speed,
                "{speed}: {first}"
            );
            settle(&mut desk, dt);
            let end = desk.balls().next().unwrap();
            let travel = end.x - start.x;
            let (expected, _) = roll_for(speed, 10.0);
            assert!(
                (travel - expected).abs() < 1e-6,
                "{speed} at {dt}: {travel}"
            );
            assert!((end.spin - start.spin - travel / NEW_RADIUS).abs() < 1e-9);
            assert!(travel < 180.0);
        }
        let (travel, _) = roll_for(speed, 10.0);
        assert!(travel > last);
        last = travel;
    }
}

#[test]
fn unequal_balls_stop_touching() {
    for (r, direction) in [(8.0, 1.0), (8.0, -1.0), (30.0, 1.0), (30.0, -1.0)] {
        let saved = [crate::objects::Saved {
            x: 500.0,
            radii: vec![r],
        }];
        let mut desk = Desk::new(1000.0, 500.0, &saved);
        let from = 500.0 - direction * (r + 80.0);
        assert!(desk.add(from));
        flick(&mut desk, from, direction * 900.0);
        settle(&mut desk, DT);
        let small = desk.balls().last().unwrap();
        let gap = (small.x - 500.0).hypot(small.y - (500.0 - r)) - r - small.r;
        assert!(gap.abs() < 1e-6, "{r}: {gap}");
    }
}

#[test]
fn a_free_ball_presses_each_stretch_of_snow_once() {
    let mut desk = Desk::new(1000.0, 500.0, &[]);
    assert!(desk.add(200.0));
    flick(&mut desk, 200.0, -600.0);
    let start = desk.balls().next().unwrap();
    let mut from = start.x;
    while desk.has_flights() {
        desk.step(DT);
        for g in desk.take_grooves() {
            assert!(!g.on_dock && g.radius == NEW_RADIUS);
            assert_eq!(g.path[1], from);
            assert!(g.path[0] < g.path[1]);
            from = g.path[0];
        }
    }
    let end = desk.balls().next().unwrap();
    assert_eq!(from, end.x);
    // Pressed snow stays under the ball's track instead of growing it.
    assert_eq!(end.r, NEW_RADIUS);
    assert!(desk.take_scoop().is_none());
}

#[test]
fn a_throw_lands_with_a_short_roll() {
    for (vx, landing) in [(300.0, 300.0 * LAND_ROLL), (1000.0, LAND_ROLL_MAX)] {
        let mut desk = Desk::new(1000.0, 500.0, &[]);
        assert!(desk.add(100.0));
        assert!(desk.grab([100.0, 492.0], 0.0));
        desk.drag([100.0, 460.0], 0.05);
        desk.drag([100.0 + vx * 0.1, 460.0], 0.15);
        desk.release(0.15);
        let start = desk.balls().next().unwrap().x;
        let air = (2.0 * 32.0 / GRAVITY).sqrt();
        settle(&mut desk, DT);
        let roll = desk.balls().next().unwrap().x - start - vx * air;
        assert!(
            (roll - roll_for(landing, 10.0).0).abs() < 0.5,
            "{vx}: {roll}"
        );
    }
}

#[test]
fn rolling_off_either_dock_edge_falls_to_the_floor_even_with_no_speed_left() {
    let dock = Some(Rect::new(200.0, 420.0, 400.0, 80.0));
    let (left_edge, right_edge) = (200.0, 600.0);
    // At ROLL_MIN, roll_for stops inside a single 60 Hz frame (left == 0.0), so placing a ball
    // exactly one full roll before the edge hits the exact-edge stop case.
    let (stop_dist, stopped) = roll_for(ROLL_MIN, DT);
    assert_eq!(stopped, 0.0);

    let cases = [
        ("right_fast", right_edge - 20.0, 300.0, true),
        ("left_fast", left_edge + 20.0, -300.0, false),
        ("right_exact_edge", right_edge - stop_dist, ROLL_MIN, true),
        (
            "left_exact_edge",
            left_edge + stop_dist - 5e-5,
            -ROLL_MIN,
            false,
        ),
        (
            "left_edge_eps",
            left_edge + stop_dist - 1e-4,
            -ROLL_MIN,
            false,
        ),
    ];

    for (name, start_x, vx, to_right) in cases {
        let mut desk = Desk::new(1000.0, 500.0, &[]);
        desk.step_on_desktop(DT, dock, &[]);
        let mut ball = crate::objects::Ball::new(start_x, NEW_RADIUS);
        ball.y = 420.0 - NEW_RADIUS;
        assert!(desk.finish_clump(ball, vx), "{name}");

        let settled = (0..300).any(|_| desk.step_on_desktop(DT, dock, &[]));
        assert!(settled, "{name}: never settled");
        assert!(!desk.has_flights(), "{name}: still in flight");

        let end = desk.balls().next().unwrap();
        assert_eq!(
            end.y,
            500.0 - NEW_RADIUS,
            "{name}: stayed hanging above floor at y={}",
            end.y
        );
        if to_right {
            assert!(end.x >= right_edge, "{name}: x={}", end.x);
        } else {
            assert!(end.x < left_edge, "{name}: x={}", end.x);
        }
    }
}
