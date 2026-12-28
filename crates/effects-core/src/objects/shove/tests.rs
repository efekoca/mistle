use super::*;

const DT: f64 = 1. / 60.;
const FLOOR: f64 = 500.;

fn desk(balls: &[(f64, &[f64])]) -> Desk {
    let saved: Vec<Saved> = balls
        .iter()
        .map(|&(x, radii)| Saved {
            x,
            radii: radii.to_vec(),
        })
        .collect();
    Desk::new(1000., FLOOR, &saved)
}

/// A sitting cat that looks to the right.
fn cat(x: f64, ground: f64) -> Body {
    Body {
        parts: [([9., -26.], 12.), ([5., -19.], 9.), ([-7., -11.], 11.)]
            .map(|([dx, dy], r)| ([x + dx, ground + dy], r)),
        paws: None,
        hit_speed: 1000.,
    }
}

fn settle(desk: &mut Desk, body: &Body, dock: Option<Rect>) {
    for _ in 0..600 {
        desk.step_on_desktop(DT, dock, &[]);
        desk.make_way(body);
    }
    assert!(!desk.has_flights());
}

fn overlap(desk: &Desk, body: &Body) -> f64 {
    desk.balls()
        .filter_map(|b| {
            let [left, right] = body.span(b, 0.)?;
            Some((b.x - left).min(right - b.x).max(0.))
        })
        .fold(0., f64::max)
}

#[test]
fn balls_of_any_size_roll_out_of_her_body() {
    for r in [8., 12., 20., 34., 60.] {
        for dx in [-60., -31., -12., 0., 7., 25., 44., 70.] {
            let mut desk = desk(&[(500. + dx, &[r])]);
            let body = cat(500., FLOOR);
            let pushed = desk.make_way(&body).is_some();
            assert_eq!(pushed, overlap(&desk, &body) > FUR, "{r} {dx}");
            settle(&mut desk, &body, None);
            let b = desk.balls().next().unwrap();
            assert!(overlap(&desk, &body) <= FUR, "{r} {dx}: {b:?}");
            assert_eq!(b.y + b.r, FLOOR);
            if !pushed {
                assert_eq!(b.x, 500. + dx);
            }
        }
    }
}

#[test]
fn a_row_of_balls_moves_together_until_it_is_against_the_wall() {
    // Three balls to the edge, one of them large, and she comes from the left.
    let mut desk = desk(&[(700., &[8.]), (740., &[20.]), (800., &[8.])]);
    let mut x = 640.;
    let stop = desk.limits([x, FLOOR], 30., None);
    assert_eq!(stop, [f64::NEG_INFINITY, 1000. - 72.]);
    while x + 26. < stop[1] {
        x += 0.5;
        desk.step_on_desktop(DT, None, &[]);
        desk.make_way(&cat(x, FLOOR));
        let balls: Vec<Ball> = desk.balls().collect();
        assert!(overlap(&desk, &cat(x, FLOOR)) < 4., "{x}: {balls:?}");
        for pair in balls.windows(2) {
            assert!(pair[1].x - pair[0].x > touch(pair[0], pair[1]) - 3., "{x}");
        }
        assert!(balls.iter().all(|b| b.x <= 1000. - b.r));
    }
    assert!(desk.balls().next().unwrap().x > 900.);
}

#[test]
fn a_heavy_ball_comes_to_rest_off_her_coat_and_ends_her_way_before_it() {
    let body = cat(500., FLOOR);
    for (r, air) in [(12., 0.), (HEAVY, AIR), (24., AIR), (60., AIR)] {
        let mut desk = desk(&[(620., &[r])]);
        desk.objects[0].flight = Some(Flight {
            vel: [-600., 0.],
            rolling: true,
            ..Flight::default()
        });
        settle(&mut desk, &body, None);
        let b = desk.balls().next().unwrap();
        let gap = b.x - body.span(b, 0.).unwrap()[1];
        assert!((gap - air).abs() < 1., "{r}: {gap}");
        // Lying there, it doesn't mind that she comes nearer as she gets up.
        assert_eq!(desk.make_way(&cat(500. + air, FLOOR)), None);
    }
    let desk = desk(&[(700., &[8.]), (740., &[20.])]);
    let stop = desk.limits([640., FLOOR], HEAVY, None)[1];
    assert_eq!(stop, 740. - 20. - CLEAR - 16.);
}

#[test]
fn a_ball_stuck_at_a_wall_passes_behind_her() {
    let mut desk = desk(&[(20., &[20.])]);
    let body = cat(52., FLOOR);
    assert!(desk.make_way(&body).is_some());
    settle(&mut desk, &body, None);
    assert!(desk.balls().next().unwrap().x > 52.);
    assert!(overlap(&desk, &body) <= FUR);
}

#[test]
fn the_taskbar_leaves_no_way_through_the_wall() {
    for gap in [0f64, 12., 30.] {
        let mut d = desk(&[(gap + 20., &[20.])]);
        let dock = Some(Rect::new(gap, 430., 1000. - gap, 70.));
        let body = cat(gap + 52., 430.);
        settle(&mut d, &body, dock);
        assert!(overlap(&d, &body) <= FUR);
    }
}

#[test]
fn the_taskbar_on_the_side_stops_a_pushed_ball() {
    let mut d = desk(&[(100., &[20.])]);
    let body = cat(100., FLOOR);
    settle(&mut d, &body, Some(Rect::new(0., 0., 64., 500.)));
    assert!(overlap(&d, &body) <= FUR);
}

#[test]
fn a_snowman_stays_and_stops_the_ball_that_is_pushed_at_it() {
    let mut desk = desk(&[(560., &[24., 16.]), (518., &[8.])]);
    let (man, ball) = (desk.saved()[0].x, 8.);
    assert_eq!(
        desk.limits([440., FLOOR], 30., None)[1],
        man - 24. - 2. * ball,
        "she stops where the ball will touch the snowman"
    );
    // Without a ball between them she may pass in front of it.
    assert_eq!(desk.limits([540., FLOOR], 30., None)[1], f64::INFINITY);
    settle(&mut desk, &cat(490., FLOOR), None);
    assert_eq!(desk.saved()[0].x, man);
    let balls: Vec<Ball> = desk.balls().collect();
    assert!(balls[2].x <= man - touch(balls[0], balls[2]) + 0.01);
}

#[test]
fn on_the_dock_she_pushes_a_ball_off_the_open_end_and_it_rolls_over_the_corner() {
    let dock = Rect::new(200., 430., 600., 70.);
    let mut desk = desk(&[(780., &[14.])]);
    desk.step_on_desktop(DT, Some(dock), &[]);
    assert_eq!(desk.balls().next().unwrap().y, 430. - 14.);
    assert_eq!(
        desk.limits([700., 430.], 30., None),
        [f64::NEG_INFINITY, f64::INFINITY]
    );
    let mut x = 730.;
    let mut last = desk.balls().next().unwrap();
    for _ in 0..400 {
        x = (x + 0.5f64).min(775.);
        desk.step_on_desktop(DT, Some(dock), &[]);
        desk.make_way(&cat(x, 430.));
        let b = desk.balls().next().unwrap();
        // It never cuts into the glass and never jumps.
        let beside = (b.x - 800.).max(0.);
        let above = (430. - b.y).max(0.);
        assert!(beside.hypot(above) > 14. - 0.01, "{b:?}");
        assert!((b.x - last.x).hypot(b.y - last.y) < 12., "{last:?} {b:?}");
        last = b;
    }
    assert_eq!(last.y, FLOOR - 14.);
    assert!(last.x >= 814.);
    assert!(!desk.has_flights());
}

#[test]
fn a_ball_let_go_over_the_corner_of_the_dock_comes_down_beside_it() {
    let dock = Some(Rect::new(200., 430., 600., 70.));
    for r in [8., 20., 45.] {
        for past in [0., 0.5, 5., 15.] {
            let mut desk = desk(&[(900., &[r])]);
            desk.step_on_desktop(DT, dock, &[]);
            assert!(desk.grab([900., FLOOR - r], 0.));
            desk.drag([800. + past, 300.], 0.1);
            desk.release(0.5);
            for _ in 0..600 {
                desk.step_on_desktop(DT, dock, &[]);
            }
            let b = desk.balls().next().unwrap();
            assert!(!desk.has_flights(), "{r} {past}: {b:?}");
            assert_eq!(b.y, FLOOR - r);
            assert!(b.x >= 800. + r - 0.01, "{r} {past}: {b:?}");
        }
    }
}

#[test]
fn a_ball_too_wide_for_the_gap_settles_on_the_dock() {
    for edge in [961., 965., 968., 980.] {
        let dock = Some(Rect::new(200., 430., edge - 200., 70.));
        let mut desk = desk(&[(100., &[20.])]);
        desk.step_on_desktop(DT, dock, &[]);
        assert!(desk.grab([100., FLOOR - 20.], 0.));
        desk.drag([980., 300.], 0.1);
        desk.release(0.5);
        let mut x = 980.;
        for _ in 0..600 {
            desk.step_on_desktop(DT, dock, &[]);
            let next = desk.balls().next().unwrap().x;
            assert!((next - x).abs() < 5., "{x} to {next}");
            x = next;
        }
        let b = desk.balls().next().unwrap();
        assert!(!desk.has_flights(), "{edge}: {b:?}");
        if edge >= 968. {
            assert!(b.x < edge && b.y == 410.);
        } else {
            assert_eq!(b.y, FLOOR - b.r);
        }
    }
}

#[test]
fn a_growing_dock_clears_every_ball_of_the_row() {
    // The small one first, then between two wide ones.
    for (end, balls) in [
        (800., &[(796., &[8.][..]), (841., &[60.][..])][..]),
        (
            620.,
            &[(665., &[60.][..]), (709., &[8.][..]), (786., &[60.][..])][..],
        ),
    ] {
        let mut d = desk(balls);
        for right in [end - 20., end, end] {
            d.step_on_desktop(DT, Some(Rect::new(200., 430., right - 200., 70.)), &[]);
        }
        let row: Vec<_> = d.balls().collect();
        assert_eq!(row.len(), balls.len());
        for (i, a) in row.iter().enumerate() {
            assert!(a.x - a.r >= end, "{a:?} in the glass");
            for b in &row[..i] {
                let apart = (a.x - b.x).abs();
                assert!(apart >= touch(*a, *b) - 0.001, "{a:?} in {b:?}");
            }
        }
    }
}

#[test]
fn a_growing_dock_cannot_push_two_balls_into_the_same_spot() {
    for end in [950., 970.] {
        let mut d = desk(&[(920., &[20.]), (960., &[20.])]);
        for right in [900., end] {
            d.step_on_desktop(DT, Some(Rect::new(200., 430., right - 200., 70.)), &[]);
        }
        let mut balls = d.balls();
        let (a, b) = (balls.next().unwrap(), balls.next().unwrap());
        assert!((a.x - b.x).abs() >= 40., "{} {}", a.x, b.x);
    }
    let mut d = desk(&[(800., &[20.])]);
    d.step_on_desktop(DT, Some(Rect::new(200., 430., 600., 70.)), &[]);
    assert_eq!(d.balls().next().unwrap().x, 820.);

    let mut d = desk(&[(965., &[20.])]);
    d.step_on_desktop(DT, Some(Rect::new(200., 430., 765., 70.)), &[]);
    assert_eq!(d.balls().next().unwrap().x, 980.);
}

#[test]
fn a_held_ball_stays_out_of_the_dock() {
    let dock = Some(Rect::new(200., 430., 600., 70.));
    let mut desk = desk(&[(100., &[20.])]);
    desk.step_on_desktop(DT, dock, &[]);
    assert!(desk.grab([100., FLOOR - 20.], 0.));
    for (at, x) in [(150., 150.), (185., 180.), (199., 180.)] {
        desk.drag([at, FLOOR - 20.], 0.1);
        assert_eq!(desk.balls().next().unwrap().x, x);
    }
    desk.drag([230., FLOOR - 20.], 0.2);
    let b = desk.balls().next().unwrap();
    assert_eq!([b.x, b.y], [230., 410.]);
}

#[test]
fn a_ball_changes_sides_only_clear_of_her() {
    let mut desk = desk(&[(300., &[20.]), (700., &[12.])]);
    let cat = Some(Rect::new(252., 448., 96., 52.));
    let sides = |desk: &mut Desk| {
        desk.sort_around(cat);
        desk.near_balls()
    };
    assert_eq!(sides(&mut desk), 0);
    // Picked up behind her, it stays behind her until it is out.
    assert!(desk.grab([300., 480.], 0.));
    desk.drag([330., 480.], 0.1);
    assert_eq!(sides(&mut desk), 0);
    // The other ball now comes first in the drawing order.
    desk.drag([500., 480.], 0.2);
    assert_eq!(sides(&mut desk), 0b10);
    // Put down in front of her, it stays there.
    desk.drag([320., 480.], 0.3);
    assert_eq!(sides(&mut desk), 0b10);
    desk.release(0.6);
    for _ in 0..30 {
        desk.step(DT);
        assert_eq!(sides(&mut desk), 0b10);
    }
    assert!(!desk.has_flights());
    desk.sort_around(None);
    assert_eq!(desk.near_balls(), 0);
}

#[test]
fn a_ball_before_the_cat_is_the_one_under_the_pointer() {
    let at = [320., 480.];
    let mut desk = desk(&[(700., &[20.])]);
    let target = crate::objects::cat::tests::target([320., FLOOR], [1000., FLOOR], |_, _| true);
    let kind = |desk: &Desk| {
        desk.hit_area(at, &[], None, ObjectLayer::Front, false)
            .unwrap()
            .kind
    };
    assert!(desk.grab([700., 480.], 0.));
    desk.sort_around(None);
    desk.drag(at, 0.1);
    desk.release(0.5);
    desk.sort_around(Some(Rect::new(272., 448., 96., 52.)));
    desk.set_cat(Some(target));
    assert_eq!(kind(&desk), HitKind::Object { front: true });
    assert!(desk.grab(at, 1.));
    assert!(desk.holding_ball());
    desk.cancel_drag(1.1);
    desk.step(DT);
    desk.sort_around(None);
    assert_eq!(kind(&desk), HitKind::Cat);
}
