use super::*;

const EDGE: Window = Window {
    id: 42,
    frame: Rect::new(84., 152., 360., 140.),
    seen: 0.,
};
const DOCK_RECT: Rect = Rect::new(100., 260., 320., 64.);
const IDLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 40_000,
    stale: false,
});

fn game(dock: Option<Rect>) -> Game {
    let mut g = Game::new(
        30,
        CatTiming {
            stroll_percent: 100,
            walk_stroll: [16_000; 2],
            ..Default::default()
        },
    );
    g.snow.set_dock(dock);
    g.cat.enable_window_perches();
    g.step();
    g
}

fn tick(g: &mut Game, windows: &[Window], idle: Option<IdleSample>) -> State {
    let state = g.tick(windows, idle);
    g.snow.step(windows, &[]);
    g.cat.sync_window_surface(&g.snow);
    state
}

fn release(g: &mut Game, at: [f64; 2], windows: &[Window]) {
    let offset = g.press();
    g.drag(offset, at[0], at[1]);
    g.desk.release(g.cat.elapsed_ms / 1000.);
    assert_eq!(tick(g, windows, None), State::Land);
}

fn seated(g: &mut Game, windows: &[Window]) {
    for _ in 0..(4. / g.snow.params().dt).ceil() as usize {
        if tick(g, windows, None) == State::Sit {
            return;
        }
    }
    panic!("did not sit: {:?}", g.cat.state);
}

#[test]
fn only_an_opted_in_capture_can_be_left_on_a_window() {
    for (opt_in, dock) in [(false, None), (true, Some(DOCK_RECT))] {
        let mut g = Game::new(30, CatTiming::default());
        g.snow.set_dock(dock);
        if opt_in {
            g.cat.enable_window_perches();
        }
        g.step();
        // The whole drag can arrive between frames, even from the Dock.
        release(&mut g, [224., 148.], &[EDGE]);
        seated(&mut g, &[EDGE]);
        let y = if opt_in { 152. } else { 324. };
        assert_eq!(g.cat.drawing.uniforms.anchor, [224., y]);
    }
}

#[test]
fn dangling_toes_select_the_edge_only_on_release_and_can_be_lifted_off_again() {
    let mut g = game(Some(DOCK_RECT));
    let offset = g.press();
    g.drag(offset, 224., 133.);
    for _ in 0..48 {
        assert!(matches!(
            tick(&mut g, &[EDGE], None),
            State::Carried | State::Dangle
        ));
        assert!(g.cat.perch.is_none() && g.desk.dragging_cat());
    }
    assert_eq!(g.cat.state, State::Dangle);
    g.desk.release(2.);
    assert_eq!(tick(&mut g, &[EDGE], None), State::Land);
    seated(&mut g, &[EDGE]);
    assert_eq!(g.cat.drawing.uniforms.anchor, [224., 152.]);
    assert_eq!(g.cat.drawing.uniforms.slot, 1);
    assert!(g.cat.dock_y.is_none());
    let offset = g.press();
    g.drag(offset, 244., 92.);
    assert_eq!(tick(&mut g, &[EDGE], None), State::Carried);
    assert!(g.cat.perch.is_none());
    g.desk.release(4.);
    assert_eq!(tick(&mut g, &[EDGE], None), State::Land);
    seated(&mut g, &[EDGE]);
    assert_eq!(g.cat.drawing.uniforms.anchor, [244., 260.]);
    assert_eq!(g.cat.drawing.uniforms.slot, DOCK as u32);
    release(&mut g, [500., 100.], &[EDGE]);
    seated(&mut g, &[EDGE]);
    assert_eq!(g.cat.drawing.uniforms.anchor, [500., 324.]);
    assert_eq!(g.cat.drawing.uniforms.slot, 0);
}

#[test]
fn walking_and_turning_stay_inside_the_uncovered_part_as_the_window_moves() {
    let mut g = game(None);
    let mut windows = [
        Window {
            id: 9,
            frame: Rect::new(360., 50., 152., 140.),
            seen: 0.,
        },
        EDGE,
    ];
    release(&mut g, [192., 150.], &windows);
    let mut walked = false;
    let mut turned = false;
    for i in 0..460 {
        let [x, _] = g.cat.drawing.uniforms.anchor;
        let shift = if i == 94 { 30. } else { 0. };
        windows[1].frame.x += shift;
        let state = tick(&mut g, &windows, IDLE);
        let [next, y] = g.cat.drawing.uniforms.anchor;
        assert!(
            (next - x - shift as f32).abs() < 1.5,
            "{state:?} {x} -> {next}"
        );
        assert!(f64::from(next) >= windows[1].frame.x + REACH);
        assert!(f64::from(next) <= windows[0].frame.x - REACH);
        assert_eq!(g.cat.drawing.uniforms.slot, 2);
        if i > 10 {
            assert_eq!(y, 152.);
        }
        walked |= state == State::Walk;
        turned |= state == State::Turn;
    }
    assert!(walked && turned);
}

#[test]
fn losing_an_edge_even_during_touchdown_starts_a_fresh_fall_from_the_visible_position() {
    let cover = Window {
        id: 7,
        frame: Rect::new(175., 50., 160., 140.),
        seen: 0.,
    };
    let narrow = Window {
        frame: Rect::new(84., 152., 155., 140.),
        ..EDGE
    };
    let replacement = Window { id: 3, ..EDGE };
    for (windows, reduced, delay, dock) in [
        (&[][..], false, 2, None),
        (&[replacement][..], true, 18, Some(DOCK_RECT)),
        (&[cover, EDGE][..], false, 84, Some(DOCK_RECT)),
        (&[narrow][..], false, 72, None),
    ] {
        let mut g = game(dock);
        g.snow.set_reduce_motion(reduced);
        release(&mut g, [224., 142.], &[EDGE]);
        for _ in 0..delay {
            tick(&mut g, &[EDGE], IDLE);
        }
        let before = g.cat.drawing.uniforms.anchor;
        assert_eq!(tick(&mut g, windows, None), State::Land);
        assert_eq!(g.cat.drawing.uniforms.anchor, before);
        assert!(g.cat.perch.is_none());
        let mut y = before[1];
        let floor = dock.map_or(324., |d| d.y as f32);
        for _ in 0..48 {
            tick(&mut g, windows, None);
            let next = g.cat.drawing.uniforms.anchor[1];
            assert!(
                (y..=floor).contains(&next) && next - y < 42.,
                "{y} -> {next}"
            );
            y = next;
        }
        assert_eq!(y, floor);
    }
}

#[test]
fn readback_requires_the_same_live_owner_even_at_identical_geometry() {
    let mut g = game(Some(DOCK_RECT));
    release(&mut g, [224., 152.], &[EDGE]);
    seated(&mut g, &[EDGE]);
    let frame = g.cat.bed_frame(g.snow.params(), g.snow.frame());
    assert_eq!(frame.upper_slot(), 1);
    let rows = [[0; COLS], [2560; COLS]];
    g.cat.set_bed(&rows, frame);
    assert!(g.cat.bed.fresh(&g.snow, 1));
    assert!(!g.cat.bed.fresh(&g.snow, DOCK));
    assert!((g.cat.bed.cat_lift(&g.cat.drawing.uniforms, &g.snow) - 7.).abs() < 1e-5);
    let other = Window { id: 17, ..EDGE };
    g.snow.hand_over(EDGE.id);
    g.snow.adopt(other.id);
    g.snow.step(&[other], &[]);
    assert_eq!(g.snow.adopted(), &[(other.id, 1)]);
    g.cat.set_bed(&rows, frame);
    assert!(!g.cat.bed.fresh(&g.snow, 1));
    assert_eq!(g.cat.bed.cat_lift(&g.cat.drawing.uniforms, &g.snow), 0.);
    g.snow.step(&[other, EDGE], &[]);
    g.cat.sync_window_surface(&g.snow);
    assert_eq!(g.cat.drawing.uniforms.slot, 2);
    assert!(!g.cat.bed.fresh(&g.snow, 2));
}

#[test]
fn a_perch_needs_headroom_and_a_full_visible_footprint_even_in_front_mode() {
    let mut g = game(None);
    g.snow.set_desktop(&mut g.desk, ObjectLayer::Front);
    let accepts = |windows: &[Window], dock, x| {
        let view = View {
            windows,
            dock,
            fade: None,
        };
        let y = windows.last().unwrap().frame.y;
        g.cat.drop_edge((&g.snow).into(), view, [x, y]).is_some()
    };
    let clipped = Window {
        frame: Rect::new(-100., 140., 260., 100.),
        ..EDGE
    };
    assert!(accepts(&[clipped], None, REACH));
    assert!(!accepts(&[clipped], None, REACH - 1.));
    assert!(!accepts(&[clipped], None, 160. - REACH + 1.));
    let high = Window {
        frame: Rect::new(0., 51., 300., 100.),
        ..EDGE
    };
    assert!(!accepts(&[high], None, 144.));
    let near = Window {
        id: 9,
        frame: Rect::new(265., 80., 140., 90.),
        seen: 0.,
    };
    assert!(!accepts(&[near, EDGE], None, 224.));
    assert!(accepts(&[near, EDGE], None, 210.));
    let view = View {
        windows: &[EDGE, near],
        ..CLEAR
    };
    assert!(
        g.cat
            .drop_edge((&g.snow).into(), view, [224., 152.])
            .is_some()
    );
    assert!(!accepts(&[EDGE], Some(near.frame), 224.));
    let low = Window {
        frame: Rect::new(0., 280., 300., 100.),
        ..EDGE
    };
    assert!(!accepts(&[low], Some(DOCK_RECT), 224.));
}

#[test]
fn perches_respect_every_work_area_edge_and_keep_excluded_windows_as_masks() {
    let mut g = game(None);
    g.cat
        .limit_window_perches(Rect::new(40., 36., 496., 256.), &[7]);
    let accepts = |x, y, id, cover| {
        let window = Window {
            id,
            frame: Rect::new(0., y, 576., 160.),
            ..EDGE
        };
        let pair = [Window { id: 7, ..window }, window];
        let windows = if cover { &pair[..] } else { &pair[1..] };
        let view = View { windows, ..CLEAR };
        g.cat.drop_edge((&g.snow).into(), view, [x, y]).is_some()
    };
    assert!(accepts(88., 88., 1, false));
    assert!(accepts(488., 291., 1, false));
    assert!(!accepts(87., 152., 1, false));
    assert!(!accepts(489., 152., 1, false));
    assert!(!accepts(224., 87., 1, false));
    assert!(!accepts(224., 292., 1, false));
    assert!(!accepts(224., 152., 7, false));
    assert!(!accepts(224., 152., 1, true));
}

#[test]
fn a_window_does_not_share_visitors_or_ball_targets_with_the_ground() {
    let mut g = game(None);
    release(&mut g, [224., 152.], &[EDGE]);
    seated(&mut g, &[EDGE]);
    g.throw(42., 190., 90., -10.);
    assert!(g.desk.has_flights());
    assert_eq!(tick(&mut g, &[EDGE], IDLE), State::Sit);
    assert!(g.cat.schedule.target().is_none());
    for dock in [None, Some(DOCK_RECT)] {
        g.snow.set_dock(dock);
        let mut visit = Visit::default();
        let mut plow = Plow::default();
        visit.start([576., 324.], dock, &[]);
        plow.start([576., 324.], dock);
        assert!(visit.running() && plow.running());
        g.snow.step_objects_with_cat(
            &mut g.desk,
            ObjectLayer::Moving,
            &[EDGE],
            4.,
            Some(0),
            Some(Play {
                cat: &mut g.cat,
                idle: IDLE,
                visit: &visit,
                plow: &plow,
            }),
        );
        assert!(!g.cat.passing.visit && !g.cat.passing.plow);
        assert_eq!(g.cat.drawing.uniforms.anchor, [224., 152.]);
    }
}

#[test]
fn a_snowball_thrown_at_a_cat_on_a_window_startles_it_and_falls_away() {
    for (side, reduced) in [(1., false), (-1., false), (1., true)] {
        let mut g = game(None);
        g.snow.set_reduce_motion(reduced);
        release(&mut g, [260., 152.], &[EDGE]);
        seated(&mut g, &[EDGE]);
        g.throw(90. * side, 200., -700. * side, -60.);
        let mut states = vec![State::Sit];
        for _ in 0..8 * 30 {
            let state = tick(&mut g, &[EDGE], None);
            if states.last() != Some(&state) {
                states.push(state);
            }
            assert_eq!(g.cat.drawing.uniforms.anchor[1], 152.);
            assert!(g.cat.schedule.target().is_none());
        }
        assert_eq!(states[1], State::Startled, "{side} {states:?}");
        assert_eq!(states.last(), Some(&State::Sit), "{side} {states:?}");
        assert_eq!(states.contains(&State::Turn), side < 0. && !reduced);
        let b = g.desk.balls().next().unwrap();
        assert!((b.y + b.r - 324.).abs() < 1., "{b:?}");
    }
}

#[test]
fn a_falling_cat_can_be_caught_mid_reach_at_each_display_rate() {
    for hz in [15, 30, 60] {
        for reduced in [false, true] {
            let mut g = Game::new(hz, CatTiming::desktop());
            g.cat.enable_window_perches();
            g.snow.set_reduce_motion(reduced);
            g.step();
            release(&mut g, [224., 148.], &[EDGE]);
            seated(&mut g, &[EDGE]);
            let first = g.cat.drawing.preview_frame().unwrap().0;
            assert_eq!(tick(&mut g, &[], None), State::Land);
            assert_eq!(g.cat.drawing.preview_frame().unwrap().0, first);
            let mut y = g.cat.drawing.uniforms.anchor[1];
            for i in 0..hz / 5 {
                if i == hz / 10 {
                    g.snow.set_reduce_motion(!reduced);
                }
                assert_eq!(tick(&mut g, &[], None), State::Land);
                let next = g.cat.drawing.uniforms.anchor[1];
                assert!(next >= y && next < 324.);
                y = next;
            }
            let before = g.cat.drawing.preview_frame().unwrap().0;
            let offset = g.press();
            g.drag(offset, 224., f64::from(y) - 10.);
            assert_eq!(g.step(), State::Carried);
            assert_eq!(g.cat.drawing.preview_frame().unwrap().0, before);
            for _ in 0..hz * 2 {
                g.step();
            }
            assert_eq!(g.cat.state, State::Dangle);
            g.desk.release(g.cat.elapsed_ms / 1000.);
            assert_eq!(g.step(), State::Land);
            g.settle();
        }
    }
}

#[test]
fn a_hand_drop_can_be_caught_through_the_last_airborne_frame() {
    for hz in [15, 30, 60] {
        for reduced in [false, true] {
            let mut g = Game::new(hz, CatTiming::desktop());
            g.cat.enable_window_perches();
            g.snow.set_reduce_motion(reduced);
            g.step();
            let flight = if reduced {
                g.cat.schedule.timing().clip(State::Land).markers[0].0[1]
            } else {
                CatTiming::fall_ms(244.)
            };
            let last = (flight as usize * hz).div_ceil(1000) - 1;
            for cut in [1, last / 2, last] {
                let offset = g.press();
                g.drag(offset, 224., 80.);
                for _ in 0..hz {
                    g.step();
                }
                assert_eq!(g.cat.state, State::Dangle);
                g.desk.release(g.cat.elapsed_ms / 1000.);
                for _ in 0..=cut {
                    assert_eq!(g.step(), State::Land);
                }
                let before = g.cat.drawing.preview_frame().unwrap().0;
                let anchor = g.cat.drawing.uniforms.anchor;
                let offset = g.press();
                assert_eq!(g.step(), State::Carried);
                assert_eq!(g.cat.drawing.preview_frame().unwrap().0, before);
                assert_eq!(g.cat.drawing.uniforms.anchor, anchor);
                g.drag(offset, 224., 80.);
                g.step();
                g.desk.release(g.cat.elapsed_ms / 1000.);
                assert_eq!(g.step(), State::Land);
                g.settle();
            }
        }
    }
}

#[test]
fn releasing_thirty_points_above_a_window_lands_on_it() {
    let mut g = game(Some(DOCK_RECT));
    release(&mut g, [224., 122.], &[EDGE]);
    seated(&mut g, &[EDGE]);
    assert_eq!(g.cat.drawing.uniforms.anchor, [224., 152.]);
    assert_eq!(g.cat.drawing.uniforms.slot, 1);

    // Sixty points above still drops past the window onto the Dock.
    release(&mut g, [244., 92.], &[EDGE]);
    seated(&mut g, &[EDGE]);
    assert_eq!(g.cat.drawing.uniforms.anchor, [244., 260.]);
    assert_eq!(g.cat.drawing.uniforms.slot, DOCK as u32);
}

#[test]
fn overlapping_windows_pick_the_smallest_visible_gap() {
    let mut g = game(None);
    g.snow.set_desktop(&mut g.desk, ObjectLayer::Front);
    let front = Window {
        id: 10,
        frame: Rect::new(84., 162., 360., 140.),
        seen: 0.,
    };
    let back = Window {
        id: 11,
        frame: Rect::new(84., 152., 360., 140.),
        seen: 0.,
    };
    let view = View {
        windows: &[front, back],
        ..CLEAR
    };
    // Both windows match in Front mode; back is closer than front even though front is higher in z-order.
    let picked = g
        .cat
        .drop_edge((&g.snow).into(), view, [224., 152.])
        .unwrap();
    assert_eq!(picked.id, back.id);
    assert_eq!(picked.y(), back.frame.y);

    // A closer negative gap beats a farther positive gap within the widened band.
    let low_front = Window {
        id: 10,
        frame: Rect::new(84., 176., 360., 140.),
        seen: 0.,
    };
    let view = View {
        windows: &[low_front, back],
        ..CLEAR
    };
    let picked = g
        .cat
        .drop_edge((&g.snow).into(), view, [224., 156.])
        .unwrap();
    assert_eq!(picked.id, back.id);

    // Visibility still filters out an occluded back window even when its gap is zero.
    let cover = Window {
        id: 12,
        frame: Rect::new(84., 144., 360., 140.),
        seen: 0.,
    };
    let view = View {
        windows: &[cover, back],
        ..CLEAR
    };
    let picked = g
        .cat
        .drop_edge((&g.snow).into(), view, [224., 152.])
        .unwrap();
    assert_eq!(picked.id, cover.id);
    assert_eq!(picked.y(), cover.frame.y);
}

#[test]
fn a_cat_behind_a_window_waits_for_nobody() {
    let mut game = Game::new(30, CatTiming::default());
    game.step();
    let x = f64::from(game.cat.drawing.uniforms.anchor[0]);
    let window = |x| Window {
        id: 1,
        frame: Rect::new(x, 200., 160., 124.),
        seen: 0.,
    };
    for (at, seat) in [(x + 60., Some(x)), (x - 80., None), (x - 240., Some(x))] {
        for _ in 0..2 {
            game.tick(&[window(at)], None);
        }
        assert_eq!(game.cat.place().seat, seat, "{at}");
    }
}
