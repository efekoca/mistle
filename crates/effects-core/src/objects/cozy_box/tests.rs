use super::*;
use crate::objects::{Desks, GRAVITY, Objects, Saved, SnowballScope};
use crate::tree::TreeGift;
use crate::{ObjectLayer, Rect};

const SIZE: [f64; 2] = [800., 500.];
const DOCK: Rect = Rect::new(200., 420., 500., 80.);
const DT: f64 = 1. / 60.;

fn window(x: f64, width: f64) -> Window {
    Window {
        id: 1,
        frame: Rect::new(x, 0., width, 500.),
        seen: 0.,
    }
}

fn show(d: &mut Desk, dock: Option<Rect>) -> [f64; 2] {
    d.set_cozy_box(true);
    assert!(!d.step_on_desktop(DT, dock, &[]));
    d.cozy_box_base().unwrap()
}

fn lift(d: &mut Desk, to: [f64; 2]) {
    let [x, y] = d.cozy_box_base().unwrap();
    assert!(d.grab([x + 10., y - 12.], 0.));
    assert!(d.dragging_cozy_box());
    d.drag([to[0] + 10., to[1] - 12.], 0.1);
}

#[test]
fn a_ball_in_front_of_the_occupied_box_takes_the_click() {
    let mut d = Desk::new(
        800.,
        500.,
        &[Saved {
            x: 306.,
            radii: vec![30.],
        }],
    );
    d.cozy_box.saved_x = Some(300.);
    show(&mut d, None);
    let mut cat = crate::objects::cat::tests::target([305.5, 483.1], SIZE, |_, _| true);
    cat.boxed = true;
    d.set_cat(Some(cat));
    let at = [306., 470.];
    assert!(d.grab(at, 1.) && d.holding_ball());
}

#[test]
fn a_box_nobody_has_moved_makes_room_when_she_grows() {
    for dock in [None, Some(Rect::new(50., 420., 700., 80.))] {
        let mut d = Desk::new(800., 500., &[]);
        let [x, _] = show(&mut d, dock);
        d.set_cat_size(2., &[]);
        // It glides there.
        assert_eq!(d.cozy_box_base().unwrap()[0], x);
        for _ in 0..120 {
            d.step_on_desktop(DT, dock, &[]);
        }
        let [moved, y] = d.cozy_box_base().unwrap();
        let fits = d.box_surfaces().any(|(ground, at)| {
            let [before, after] = box_room(ground, dock, 500., 2.);
            at == y && moved >= ground[0] + before && moved <= ground[1] - after
        });
        assert!(fits, "{dock:?}: {moved}");
        assert!(moved < x);
        d.set_cat_size(1., &[]);
        d.step_on_desktop(DT, dock, &[]);
        assert_eq!(d.cozy_box_base().unwrap()[0], moved);
    }
    let mut d = Desk::new(800., 500., &[]);
    show(&mut d, None);
    d.cozy_box.saved_x = Some(700.);
    d.set_cat_size(2., &[]);
    for _ in 0..120 {
        d.step_on_desktop(DT, None, &[]);
    }
    assert_eq!(d.cozy_box_base().unwrap()[0], 700.);
}

#[test]
fn a_window_does_not_cost_a_larger_cat_the_way_out_of_the_box() {
    let cover = window(0., 500.);
    let mut d = Desk::new(800., 500., &[]);
    show(&mut d, None);
    d.set_cat_size(2., &[cover]);
    for _ in 0..120 {
        d.step_on_desktop(DT, None, &[cover]);
    }
    let [x, _] = d.cozy_box_base().unwrap();
    let [before, after] = box_room([0., 800.], None, 500., 2.);
    assert!((before..=800. - after).contains(&x), "{x}");
}

#[test]
fn free_spots_allow_both_leaps_on_one_level() {
    for dock in [
        None,
        Some(DOCK),
        Some(Rect::new(0., 0., 64., 500.)),
        Some(Rect::new(736., 10., 64., 490.)),
    ] {
        let mut d = Desk::new(800., 500., &[]);
        assert_eq!(d.cozy_box_base(), None);
        let [x, y] = show(&mut d, dock);
        assert!(x >= 400.);
        assert_eq!(y, if dock == Some(DOCK) { 420. } else { 500. });
        assert!(
            d.box_surfaces()
                .any(|([l, r], h)| h == y && x - l >= LEAP[0] && r - x >= LEAP[1])
        );
        d.step_on_desktop(DT, dock, &[window(x - 100., 200.)]);
        assert_eq!(d.cozy_box_base(), Some([x, y]));
    }
}

#[test]
fn beside_a_short_dock_there_is_room_to_come_and_go() {
    for (width, dock, expected) in [
        (1512., Rect::new(456., 431., 600., 69.), [1250., 500.]),
        (1512., Rect::new(335., 431., 842., 69.), [997.75, 431.]),
        (2560., Rect::new(780., 431., 1000., 69.), [1974., 500.]),
        (2560., Rect::new(980., 431., 600., 69.), [1920., 500.]),
    ] {
        let mut d = Desk::new(width, 500., &[]);
        assert_eq!(show(&mut d, Some(dock)), expected);
    }
}

#[test]
fn a_place_that_she_can_use_comes_before_the_right_half() {
    let bar = Rect::new(0., 913., 1512., 69.);
    let dock = Rect::new(100., 913., 1312., 69.);
    let tall = Rect::new(278., 897., 956., 85.);
    for (dock, [left, right], bottom) in [
        (None, [228., 1512.], 982.),
        (None, [400., 1350.], 982.),
        (Some(bar), [228., 1512.], 913.),
        (Some(bar), [400., 1350.], 913.),
        (Some(dock), [329., 1440.], 982.),
        (Some(tall), [523., 1512.], 982.),
        (Some(tall), [277., 1512.], 982.),
    ] {
        let mut d = Desk::new(1512., 982., &[]);
        d.set_cozy_box(true);
        let cover = Window {
            frame: Rect::new(left, 0., right - left, bottom),
            ..window(0., 0.)
        };
        d.step_on_desktop(DT, dock, &[cover]);
        let [x, y] = d.cozy_box_base().unwrap();
        assert!(x + HALF <= left || x - HALF >= right, "{dock:?} {x}");
        let mut grounds = d.box_surfaces().filter(|&(_, at)| at == y);
        let (ground, _) = grounds.find(|([l, r], _)| (*l..*r).contains(&x)).unwrap();
        let [before, after] = box_room(ground, dock, 982., 1.);
        assert!(
            ground[0] + before <= x && x + after <= ground[1],
            "{dock:?} {x}"
        );
    }
}

#[test]
fn avoids_the_scaled_tree_gifts_stacks_and_windows() {
    let mut d = Desk::new(
        1400.,
        500.,
        &[
            Saved {
                x: 1060.,
                radii: vec![30., 18.],
            },
            Saved {
                x: 800.,
                radii: vec![20.],
            },
        ],
    );
    d.set_tree(true, false);
    d.set_tree_layout(1.5, 0.);
    d.set_tree_gifts(&[TreeGift { style: 3, x: 142. }]);
    d.tree.saved_x = Some(600.);
    d.set_cozy_box(true);
    d.step_on_desktop(DT, None, &[window(0., 500.)]);
    let [x, _] = d.cozy_box_base().unwrap();
    assert!(x - LEAP[0] >= 1090. && x + LEAP[1] <= 1400.);
    for (gift, expected) in [(false, 65.), (true, 97.)] {
        let mut d = Desk::new(920., 500., &[]);
        d.set_tree(true, false);
        d.tree.saved_x = Some(630.);
        if gift {
            d.set_tree_gifts(&[TreeGift { style: 3, x: 142. }]);
        }
        d.set_cozy_box(true);
        d.step_on_desktop(DT, None, &[window(0., 620.)]);
        let [x, _] = d.cozy_box_base().unwrap();
        assert!(x - HALF >= 630. + expected);
    }
}

#[test]
fn a_new_ball_takes_the_dock_before_it_covers_the_box() {
    let dock = Some(Rect::new(100., 420., 600., 80.));
    let mut d = Desk::new(800., 500., &[]);
    d.cozy_box.saved_x = Some(50.);
    assert_eq!(show(&mut d, dock), [50., 500.]);
    d.make_snowball(50., dock, &[window(700., 100.)], true)
        .unwrap();
    let ball = d.balls().next().unwrap();
    assert_eq!(ball.y + ball.r, 420.);
}

#[test]
fn new_balls_and_the_tree_keep_clear_of_the_box_if_they_can() {
    for dock in [None, Some(DOCK)] {
        let mut d = Desk::new(800., 500., &[]);
        let [x, y] = show(&mut d, dock);
        d.make_snowball(x, dock, &[], true).unwrap();
        let ball = d.balls().next().unwrap();
        assert_eq!(ball.y + ball.r, y);
        assert!((ball.x - x).abs() >= HALF + ball.r);
    }
    let mut d = Desk::new(800., 500., &[]);
    let [x, _] = show(&mut d, None);
    let crowd = [window(0., x - HALF), window(x + HALF, 800. - x - HALF)];
    d.make_snowball(x, None, &crowd, true).unwrap();
    assert!((d.balls().next().unwrap().x - x).abs() < HALF);
    let mut d = Desk::new(800., 500., &[]);
    d.cozy_box.saved_x = Some(100.);
    let [x, _] = show(&mut d, None);
    d.set_tree(true, true);
    d.step(DT);
    assert!(d.tree_base().unwrap()[0] >= x + HALF + 65.);
}

#[test]
fn exact_fits_crowding_tiny_screens_and_short_docks() {
    let mut d = Desk::new(800., 500., &[]);
    d.set_cozy_box(true);
    d.step_on_desktop(DT, None, &[window(0., 708.)]);
    assert_eq!(d.cozy_box_base(), Some([754., 500.]));
    let mut d = Desk::new(800., 500., &[]);
    d.set_cozy_box(true);
    d.step_on_desktop(
        DT,
        Some(Rect::new(560., 460., 80., 40.)),
        &[window(0., 800.)],
    );
    let [x, y] = d.cozy_box_base().unwrap();
    assert!(y == 500. && (x + HALF <= 560. || x - HALF >= 640.));
    for (w, h, base) in [
        (92., 36., Some([46., 36.])),
        (91., 80., None),
        (300., 34., None),
    ] {
        let mut d = Desk::new(w, h, &[]);
        d.set_cozy_box(true);
        d.step(DT);
        assert_eq!(d.cozy_box_base(), base);
    }
}

#[test]
fn release_or_loss_of_the_pointer_falls_straight_down_without_bouncing() {
    for fps in [15, 30, 60, 120] {
        let dt = 1. / f64::from(fps);
        for (x, ground) in [(90., 500.), (410., 420.), (750., 500.)] {
            let mut d = Desk::new(800., 500., &[]);
            show(&mut d, Some(DOCK));
            lift(&mut d, [x, 94.]);
            assert_eq!(d.cozy_box_base(), Some([x, 94.]));
            assert!(!d.step_on_desktop(dt, Some(DOCK), &[]));
            if x == 410. {
                d.cancel_drag(0.1);
            } else {
                d.release(0.1);
            }
            assert_eq!(d.cozy_box_base(), Some([x, 94.]));
            for i in 1..=fps {
                assert_eq!(
                    d.step_on_desktop(dt, Some(DOCK), &[window(0., 800.)]),
                    i == 1
                );
                let [cx, cy] = d.cozy_box_base().unwrap();
                let drop = GRAVITY * dt * dt * f64::from(i * (i + 1)) / 2.;
                assert_eq!(cx, x);
                assert!((cy - (94. + drop).min(ground)).abs() < 1e-8);
            }
            assert_eq!(d.cozy_box_base(), Some([x, ground]));
        }
    }
}

#[test]
fn dock_changes_in_flight_in_hand_and_at_rest_are_continuous() {
    let mut d = Desk::new(800., 500., &[]);
    let [x, _] = show(&mut d, None);
    for dock in [Some(DOCK), None] {
        let was = d.cozy_box_base();
        d.step_on_desktop(0., dock, &[]);
        assert_eq!(d.cozy_box_base(), was);
        d.step_on_desktop(DT, dock, &[]);
        let y = d.cozy_box_base().unwrap()[1];
        assert!(y > 420. && y < 500.);
        d.step_on_desktop(1., dock, &[]);
        assert_eq!(
            d.cozy_box_base(),
            Some([x, if dock.is_some() { 420. } else { 500. }])
        );
    }
    lift(&mut d, [400., 150.]);
    for dock in [Some(DOCK), None, Some(DOCK)] {
        d.step_on_desktop(DT, dock, &[]);
        assert_eq!(d.cozy_box_base(), Some([400., 150.]));
    }
    d.release(0.2);
    for dock in [None, Some(DOCK), None, Some(DOCK)] {
        let was = d.cozy_box_base();
        d.step_on_desktop(0., dock, &[]);
        assert_eq!(d.cozy_box_base(), was);
        d.step_on_desktop(DT, dock, &[]);
    }
    d.step_on_desktop(1., Some(DOCK), &[]);
    assert_eq!(d.cozy_box_base(), Some([400., 420.]));
    let moved = Some(Rect::new(370., 390., 400., 110.));
    d.step_on_desktop(DT, moved, &[]);
    let [x, y] = d.cozy_box_base().unwrap();
    assert!((x - 400.).abs() < 3. && (y - 420.).abs() < 3.);
    d.step_on_desktop(1., moved, &[]);
    assert_eq!(d.cozy_box_base(), d.box_support(400.));
}

#[test]
fn the_hand_crosses_a_dock_end_and_the_box_settles_wholly_on_one_surface() {
    for (edge, landing) in [(198., [154., 500.]), (220., [266., 420.])] {
        let mut d = Desk::new(800., 500., &[]);
        show(&mut d, Some(DOCK));
        lift(&mut d, [150., 100.]);
        for x in 151..=edge as i32 {
            let x = f64::from(x);
            d.drag([x + 10., 88.], 0.2);
            assert_eq!(d.cozy_box_base(), Some([x, 100.]));
        }
        d.release(0.3);
        assert_eq!(d.cozy_box_base(), Some([edge, 100.]));
        d.step_on_desktop(1., Some(DOCK), &[]);
        assert_eq!(d.cozy_box_base(), Some(landing));
        assert_eq!(d.cozy_box.saved_x, Some(landing[0]));
    }
}

#[test]
fn bands_follow_the_box_and_balls_win_overlaps() {
    let mut d = Desk::new(800., 500., &[]);
    d.tree.saved_x = Some(600.);
    d.cozy_box.saved_x = Some(600.);
    d.set_tree(true, false);
    let [x, y] = show(&mut d, None);
    let at = [x, y - 12.];
    assert!(d.tree_hit(at).is_some());
    assert_eq!(
        d.hit_area(at, &[], None, ObjectLayer::Behind, false)
            .unwrap()
            .rect,
        d.cozy_box_hit(at).unwrap()
    );
    assert!(
        d.hit_area(at, &[window(0., 800.)], None, ObjectLayer::Moving, false)
            .is_none()
    );
    assert!(
        d.hit_area(at, &[window(0., 800.)], None, ObjectLayer::Front, false)
            .is_some()
    );
    for outside in [[x + 40., y - 32.], [x - 42., y - 2.], [x, y]] {
        assert!(d.cozy_box_hit(outside).is_none());
    }
    assert!(!d.cozy_box_front(ObjectLayer::Moving, false));
    assert!(d.cozy_box_front(ObjectLayer::Front, false));
    lift(&mut d, [-230., -50.]);
    assert!(d.cozy_box_front(ObjectLayer::Moving, false));
    assert!(!d.cozy_box_front(ObjectLayer::Behind, false));
    assert_eq!(d.cozy_box_base(), Some([HALF, HEIGHT]));
    d.drag([1500., 100.], 0.2);
    assert_eq!(d.cozy_box_base(), Some([800. - HALF, 112.]));
    d.set_cozy_box(false);
    assert!(!d.holding() && d.cozy_box_base().is_none());
    d.release(0.3);
    assert_eq!(show(&mut d, None), [x, y]);
    d.add(x);
    let cat = crate::objects::cat::tests::target([x, y], SIZE, |_, _| true);
    d.set_cat(Some(cat));
    assert!(d.grab(at, 0.35) && d.holding_cat());
    d.cancel_cat();
    assert!(d.grab(at, 0.4) && d.holding_ball());
    d.set_cozy_box(false);
    assert!(d.holding_ball());
}

#[test]
fn each_display_keeps_only_its_last_finished_x() {
    let mut desks = Desks {
        path: Some("objects.json".into()),
        ..Desks::default()
    };
    for (key, x) in [("a", 280.5), ("b", 490.75)] {
        desks.desk(key, SIZE, |d| {
            show(d, None);
            lift(d, [x, 180.]);
        });
        assert!(!desks.to_save().unwrap().1.cozy_box_x.contains_key(key));
        desks.desk(key, SIZE, |d| {
            d.release(0.2);
            assert!(d.step(DT));
            d.set_cozy_box(false);
        });
    }
    desks.clear(SnowballScope::All);
    let disk = serde_json::to_value(desks.to_save().unwrap().1).unwrap();
    assert!(disk.get("cozy_box_y").is_none());
    let mut restored = Desks {
        kept: serde_json::from_value(disk).unwrap(),
        ..Desks::default()
    };
    for (key, x) in [("b", 490.75), ("a", 280.5)] {
        assert_eq!(restored.desk(key, SIZE, |d| show(d, Some(DOCK))), [x, 420.]);
    }
    let read: Objects = serde_json::from_str(
        r#"{"tree_x":{"a":112},"cozy_box_x":{"a":-10,"b":"oops","c":320,"d":null,"e":3}}"#,
    )
    .unwrap();
    assert_eq!(read.cozy_box_x, BTreeMap::from([("c".into(), 320.)]));
    assert_eq!(read.tree_x["a"], 112.);
}

#[test]
fn plowing_removing_and_restoring_snow_never_move_the_box() {
    let mut desks = Desks {
        path: Some("objects.json".into()),
        ..Desks::default()
    };
    let base = desks.desk("a", SIZE, |d| {
        let base = show(d, Some(DOCK));
        d.plow(
            Some(crate::objects::Blade {
                path: [0., 800.],
                on_dock: false,
            }),
            DT,
        );
        d.plow(None, DT);
        assert_eq!(d.cozy_box_base(), Some(base));
        d.add(110.);
        base
    });
    desks.clear(SnowballScope::All);
    desks
        .undo_removal(&[("a".into(), SIZE)], |_| Ok(()))
        .unwrap();
    desks.desk("a", SIZE, |d| {
        assert_eq!(d.count(), 1);
        assert_eq!(d.cozy_box_base(), Some(base));
        d.step_on_desktop(1., None, &[]);
        assert_eq!(d.cozy_box_base(), Some([base[0], 500.]));
        lift(d, [280., 100.]);
    });
    assert!(desks.hide_cozy_box());
    assert!(desks.to_save().unwrap().1.cozy_box_x.is_empty());
    assert!(!desks.holding());
    assert_eq!(desks.desk("a", SIZE, |d| show(d, Some(DOCK))), base);
}
