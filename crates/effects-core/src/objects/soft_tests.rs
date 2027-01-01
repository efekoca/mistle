use super::*;

fn overlap(bottom: Ball, top: Ball) -> f64 {
    top.center_y() + top.axes()[1] - (bottom.center_y() - bottom.axes()[1])
}

fn drop_on_stack(height: f64, fps: u32, reduced: bool) -> f64 {
    let dt = 1. / f64::from(fps);
    let mut desk = Desk::new(
        640.,
        480.,
        &[
            Saved {
                x: 210.,
                radii: vec![54., 40.],
            },
            Saved {
                x: 520.,
                radii: vec![32.],
            },
        ],
    );
    desk.set_reduce_motion(reduced);
    let initial: Vec<_> = desk.balls().collect();
    let existing = overlap(initial[0], initial[1]);
    assert!(desk.grab([520., 448.], 0.));
    let top = initial[1];
    desk.drag([top.x, top.center_y() - top.axes()[1] - 32. - height], 0.4);
    for _ in 0..fps {
        desk.step(dt);
    }
    desk.release(1.5);
    let mut joint = 0.;
    let mut top_y = 0.;
    let mut first = None;
    for _ in 0..fps * 2 {
        desk.step(dt);
        if desk.snowman_heads() != 0b100 {
            continue;
        }
        let b: Vec<_> = desk.balls().collect();
        let y = b[2].center_y() - b[2].axes()[1];
        assert!(y >= top_y - 1e-8, "rebound at {fps} fps: {top_y} -> {y}");
        top_y = y;
        let depth = overlap(b[1], b[2]);
        assert!(depth >= joint - 1e-8);
        joint = depth;
        first.get_or_insert(depth);
    }
    let b: Vec<_> = desk.balls().collect();
    let first = first.unwrap();
    assert!(
        overlap(b[0], b[1]) > existing,
        "lower contact did not absorb the added load"
    );
    if reduced {
        assert_eq!(first, joint);
    } else {
        assert!(
            joint > first + 0.5,
            "joint snapped to {first} and settled at {joint}"
        );
    }
    assert_eq!(
        desk.saved(),
        [Saved {
            x: 210.,
            radii: vec![54., 40., 32.]
        }]
    );
    joint
}

#[test]
fn contact_broadens_with_mass_and_drop_energy_and_stays_crushed() {
    for fps in [15, 30, 60] {
        let soft = drop_on_stack(10., fps, false);
        let hard = drop_on_stack(166., fps, false);
        assert!(hard > soft + 2. && hard < 32. * 0.35, "{soft} -> {hard}");
        assert!((hard - drop_on_stack(166., fps, true)).abs() < 1e-7);
    }
}

#[test]
fn releasing_the_head_in_place_has_no_drop_energy() {
    for fps in [15, 30, 60] {
        let mut desk = Desk::new(
            480.,
            320.,
            &[Saved {
                x: 240.,
                radii: vec![42., 30.],
            }],
        );
        let before = desk.balls().collect::<Vec<_>>();
        assert!(desk.grab([240., before[1].center_y()], 0.));
        desk.release(0.2);
        desk.step(1. / f64::from(fps));
        assert_eq!(desk.snowman_heads(), 0b10);
        for (ball, original) in desk.balls().zip(&before) {
            assert_eq!(ball.axes(), original.axes(), "release at {fps} fps");
        }
    }
}

fn drop_peak(fps: u32, height: f64, dock: Option<Rect>, reduced: bool) -> f64 {
    let dt = 1. / f64::from(fps);
    let floor = dock.map_or(480., |d| d.y);
    let mut desk = Desk::new(
        640.,
        480.,
        &[Saved {
            x: 280.,
            radii: vec![46.],
        }],
    );
    desk.set_reduce_motion(reduced);
    desk.step_on_desktop(dt, dock, &[]);
    let saved = desk.saved();
    let first = desk.balls().next().unwrap();
    assert!(desk.grab([first.x, first.y], 0.));
    desk.drag([first.x, first.y - height], 0.2);
    for _ in 0..2 * fps {
        desk.step_on_desktop(dt, dock, &[]);
    }
    let free = desk.balls().next().unwrap();
    assert_eq!(free.axes(), [46., 46.]);
    assert_eq!(free.contact(), 0.);
    desk.release(2.5);
    let mut low = first.r;
    let mut landed = false;
    for _ in 0..3 * fps {
        let newly_saved = desk.step_on_desktop(dt, dock, &[]);
        assert!(!newly_saved || !landed);
        landed |= newly_saved;
        let b = desk.balls().next().unwrap();
        let [rx, ry] = b.axes();
        assert_eq!(b.r, first.r);
        assert_eq!(b.seed(), first.seed());
        if landed {
            assert!((b.center_y() + ry - floor).abs() < 1e-8);
            assert!(rx > first.r && ry < first.r);
            assert!(ry <= low, "rebounded at {fps} fps: {low} to {ry}");
            low = ry;
        } else {
            assert_eq!(b.contact(), 0.);
        }
    }
    assert!(landed);
    assert_eq!(desk.saved(), saved);
    assert!(low < first.axes()[1]);
    (first.axes()[1] - low) / first.r
}

#[test]
fn the_drop_controls_the_dent_on_floor_and_dock_without_changing_saved_snow() {
    for dock in [None, Some(Rect::new(30., 402., 580., 78.))] {
        let mut hard = vec![];
        for fps in [15, 30, 60] {
            let low = drop_peak(fps, 12., dock, false);
            let high = drop_peak(fps, 205., dock, false);
            assert!(
                high > low + 0.015 && high < 0.03,
                "{fps} fps: {high} vs {low}"
            );
            assert_eq!(drop_peak(fps, 205., dock, true), high);
            hard.push(high);
        }
        assert!(
            hard.iter().all(|peak| (peak - hard[0]).abs() < 0.012),
            "{hard:?}"
        );
    }
}

#[test]
fn lifting_the_upper_stack_does_not_teleport_it_or_leave_the_base_compressed() {
    let mut desk = Desk::new(
        480.,
        320.,
        &[Saved {
            x: 200.,
            radii: vec![50., 44., 36.],
        }],
    );
    let balls: Vec<_> = desk.balls().collect();
    for pair in balls.windows(2) {
        let [lower, upper] = [pair[0], pair[1]];
        let join = upper.center_y() + upper.axes()[1] - (lower.center_y() - lower.axes()[1]);
        assert!((0.14..0.20).contains(&(join / upper.r)));
    }
    let at = [200., balls[1].center_y()];
    assert!(desk.grab(at, 0.));
    desk.drag(at, 0.05);
    for (a, b) in desk.balls().zip(&balls) {
        assert!((a.center_y() - b.center_y()).abs() < 1e-8);
        assert_eq!(a.seed(), b.seed());
    }
    desk.drag([350., 220.], 0.5);
    for _ in 0..120 {
        assert!(!desk.step(1. / 60.));
    }
    let alone = desk.balls().next().unwrap();
    assert!(alone.axes()[1] > balls[0].axes()[1]);
    assert_eq!(alone.r, balls[0].r);
    assert_eq!(desk.snowman_heads(), 0b100);
}

#[test]
fn rolling_on_the_support_preserves_load_and_relief_but_turns_the_material() {
    let mut desk = Desk::new(
        480.,
        320.,
        &[Saved {
            x: 120.,
            radii: vec![40.],
        }],
    );
    let initial = desk.balls().next().unwrap();
    assert!(desk.grab([120., 280.], 0.));
    desk.drag([200., 280.], 0.5);
    desk.step(1. / 30.);
    let rolled = desk.balls().next().unwrap();
    assert_eq!(rolled.axes(), initial.axes());
    assert_eq!(rolled.seed(), initial.seed());
    assert_eq!(rolled.spin, 2.);
    assert!(desk.take_scoop().is_some());
    desk.gain(800.);
    desk.step(1. / 30.);
    let grown = desk.balls().next().unwrap();
    assert!(grown.r > initial.r);
    assert!((grown.center_y() + grown.axes()[1] - 320.).abs() < 1e-8);
    assert_eq!(grown.seed(), initial.seed());
    assert_eq!(grown.spin, rolled.spin);
}
