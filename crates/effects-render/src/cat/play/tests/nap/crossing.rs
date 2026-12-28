//! Over one or both ends of the Dock to the Cozy Box.
use super::*;

const DOCK: Rect = Rect::new(335., 913., 842., 69.);
const RIGHT: f64 = 1339.7;

fn scene(fps: usize, x: f64, box_x: f64, dock: Rect) -> Scene {
    furnished(fps, x, box_x, dock, &[])
}

fn furnished(fps: usize, x: f64, box_x: f64, dock: Rect, objects: &[Saved]) -> Scene {
    let mut s = Scene::facing(Facing::Right, fps, x, Some(dock), drowsy);
    s.g.desk = Desk::new(SCREEN[0], SCREEN[1], objects);
    s.g.desk.set_cozy_box(true);
    s.step();
    s.put_box([box_x, 700.]);
    let g = &mut s.g;
    g.cat.schedule = CatSchedule::new(17, x, drowsy());
    g.cat.elapsed_ms = 0.;
    s.idle = None;
    s
}

fn crossing(fps: usize) -> Scene {
    let mut s = scene(fps, 200., RIGHT, DOCK);
    s.g.cat = s.g.cat.arriving(&s.g.snow);
    s
}

#[test]
fn from_the_left_edge_over_the_dock_to_sleep_beside_a_busy_user() {
    for fps in RATES {
        let mut s = crossing(fps);
        let mut seen = vec![];
        let mut prev = None;
        for _ in 0..150 * fps {
            let state = s.snowy_step();
            let at = s.at();
            if seen.last() != Some(&state) {
                seen.push(state);
            }
            if let Some(last) = prev {
                let delta = distance(last, at);
                let speed = match state {
                    Vault => 520.,
                    Hop => 420.,
                    _ => 30.,
                };
                assert!(
                    delta <= speed / fps as f64 + 0.75,
                    "{fps} {state:?} {last:?} -> {at:?}"
                );
            }
            prev = Some(at);
            if state == Sleep && s.in_box() {
                break;
            }
        }
        assert_eq!(
            seen.iter().filter(|&&state| state == Vault).count(),
            2,
            "{seen:?}"
        );
        assert!(seen.ends_with(&NAP[..7]), "{seen:?}");
        assert!(s.in_box());
    }
}

/// Skip uneventful stretches, then sample the chosen clip from its first frame.
fn peer(s: &mut Scene) {
    s.step();
    for _ in 0..180 {
        if s.g.cat.state == Peer {
            return;
        }
        s.g.cat.elapsed_ms += 950.;
        s.step();
    }
    panic!("never looked toward the landing from {:?}", s.at());
}

fn at_vault(down: bool, ms: usize) -> Scene {
    let mut s = scene(30, if down { 900. } else { 190. }, RIGHT, DOCK);
    peer(&mut s);
    s.until(Vault);
    s.g.cat.elapsed_ms += ms as f64;
    assert_eq!(s.step(), Vault);
    s
}

#[test]
fn she_can_come_from_the_right_to_either_of_the_other_grounds() {
    for (box_x, jumps) in [(850., 1), (182., 2)] {
        let mut s = scene(30, 1390., box_x, DOCK);
        for _ in 0..jumps {
            peer(&mut s);
            s.until(Vault);
            let x = s.at()[0];
            s.until(Stand);
            assert!(s.at()[0] < x);
        }
        peer(&mut s);
        assert!((s.at()[0] - box_x + 112.).abs() <= 18.);
        s.until(Sleep);
        assert!(s.in_box());
    }
}

#[test]
fn snowballs_and_a_snowman_on_the_way_stay_where_they_are() {
    let object = |x, radii: &[f64]| Saved {
        x,
        radii: radii.to_vec(),
    };
    for ball in [8., 12., 24., 40.] {
        let objects = [
            object(250., &[ball]),
            object(387., &[ball]),
            object(620., &[9.2, 8.]),
            object(729., &[ball]),
            object(1233., &[ball]),
        ];
        let mut s = furnished(30, 190., RIGHT, DOCK, &objects);
        let mut seen = vec![];
        for _ in 0..95 * 30 {
            let state = s.step();
            if seen.last() != Some(&state) {
                seen.push(state);
            }
            if state == Sleep && s.in_box() {
                break;
            }
        }
        assert!(s.in_box(), "{ball} {seen:?} {:?}", s.at());
        assert_eq!(s.g.desk.saved(), objects, "{ball}");
    }
}

#[test]
fn a_ball_beside_the_box_keeps_her_neither_out_nor_in() {
    for radius in [14., 24., 40.] {
        for gap in [70., 98.] {
            let ball = [Saved {
                x: RIGHT + gap,
                radii: vec![radius],
            }];
            let mut s = furnished(30, 1230., RIGHT, DOCK, &ball);
            for _ in 0..2 {
                s.idle = None;
                s.until(Sleep);
                assert!(s.in_box(), "{radius} {gap}");
                s.idle = IDLE;
                s.until(Stretch);
                assert!((s.at()[0] - RIGHT - 98.).abs() < 1., "{:?}", s.at());
                s.until(Sit);
            }
            // She stands before it, and it stays where it was.
            assert_eq!(s.g.desk.saved(), ball);
        }
    }
}

fn clears_edge(s: &Scene, dock: Rect) {
    let at = s.at();
    let outline = s.g.cat.drawing.outline(at).unwrap();
    for (row, bits) in outline.rows.into_iter().enumerate() {
        if bits == 0 {
            continue;
        }
        let bottom = outline.corner[1] + (row as f64 + 1.) * outline.axes[1][1];
        if bottom <= dock.y + 1. + 1e-4 {
            continue;
        }
        let [a, b] = [bits.trailing_zeros(), 128 - bits.leading_zeros()]
            .map(|i| outline.corner[0] + f64::from(i) * outline.axes[0][0]);
        assert!(
            a.max(b) <= dock.x || a.min(b) >= dock.x + dock.width,
            "{dock:?} at {at:?}, x {a}..{b} y {bottom}"
        );
    }
}

#[test]
fn even_the_tail_clears_the_corner_in_both_directions() {
    let _ = testing::require_cat_frames!();
    for height in [40., 55., 69., 80., 85., 90., 95., 100.] {
        let dock = Rect::new(DOCK.x, SCREEN[1] - height, DOCK.width, height);
        for (x, box_x) in [(190., RIGHT), (1390., 182.)] {
            let mut s = scene(120, x, box_x, dock);
            for up in [true, false] {
                peer(&mut s);
                s.until(Vault);
                s.g.cat.elapsed_ms += 950.;
                let mut samples = 0;
                while s.step() == Vault {
                    clears_edge(&s, dock);
                    let u = &s.g.cat.drawing.uniforms;
                    if u.land_t < 1. {
                        assert_eq!(u.from_slot == 0, up);
                        assert_eq!(u.slot == 0, !up);
                        samples += 1;
                    } else if samples > 0 {
                        break;
                    }
                }
                assert!(samples >= 48);
            }
        }
    }
}

/// Round over the end of the Dock, back into a box with no room beside it.
#[test]
fn from_beyond_a_close_box_up_past_the_corner_and_down_into_it() {
    let _ = testing::require_cat_frames!();
    for height in [40., 69., 100.] {
        let dock = Rect::new(DOCK.x, SCREEN[1] - height, DOCK.width, height);
        for gap in [46., 90., 128.] {
            let box_x = dock.x + dock.width + gap;
            let mut s = scene(60, box_x + 98., box_x, dock);
            for state in [Vault, Hop] {
                peer(&mut s);
                s.until(state);
                s.g.cat.elapsed_ms += 1000.;
                let mut last = s.at();
                while s.step() == state && !s.in_box() {
                    let at = s.at();
                    assert!(
                        distance(last, at) < 12.,
                        "{height} {gap} {last:?} -> {at:?}"
                    );
                    clears_edge(&s, dock);
                    last = at;
                }
            }
            s.until(Sleep);
            assert!(s.in_box());
        }
    }
}

/// On the Dock before a box that is this far from its end.
fn beside(fps: usize, gap: f64, dock: Rect) -> Scene {
    let mut s = scene(fps, 900., dock.x + dock.width + gap, dock);
    peer(&mut s);
    s.until(Hop);
    s
}

#[test]
fn from_the_dock_straight_into_a_box_right_beside_it() {
    let _ = testing::require_cat_frames!();
    for height in [40., 69., 100.] {
        let dock = Rect::new(DOCK.x, SCREEN[1] - height, DOCK.width, height);
        for gap in [46., 80., 120., 149.] {
            for fps in RATES {
                let mut s = beside(fps, gap, dock);
                assert_eq!(s.at()[1], dock.y);
                s.snowy_step();
                let mut last = s.at();
                while s.snowy_step() == Hop {
                    let at = s.at();
                    assert!(
                        distance(last, at) <= 620. / fps as f64 + 0.75,
                        "{height} {gap} {fps} {last:?} -> {at:?}"
                    );
                    last = at;
                }
                assert_eq!(s.g.cat.state, Settle);
                assert!(distance(last, s.at()) < 30. / fps as f64 && s.in_box());
            }
        }
    }
}

#[test]
fn a_box_beside_the_dock_or_the_dock_itself_changes_in_the_last_moment() {
    for ms in [200, 900, 1100, 1400, 1700] {
        for change in 0..5 {
            let mut s = beside(30, 100., DOCK);
            s.g.cat.elapsed_ms += ms as f64;
            assert_eq!(s.snowy_step(), Hop);
            let flying = ms > 1060;
            let last = s.at();
            match change {
                0 => s.g.desk.set_cozy_box(false),
                1 => s.hold_box([1290., 965.]),
                2 => s.g.snow.set_dock(None),
                3 => s.g.snow.set_dock(Some(Rect::new(363., 913., 786., 69.))),
                _ => s.start(),
            }
            let state = s.snowy_step();
            assert!(distance(last, s.at()) < 24., "{ms} {change} {state:?}");
            let on = flying && change != 0 || change == 4;
            for _ in 0..240 {
                s.snowy_step();
                if on && s.in_box() {
                    break;
                }
            }
            assert_eq!(s.in_box(), on, "{ms} {change} {state:?} {:?}", s.at());
        }
    }
}

#[test]
fn a_dock_that_goes_as_she_takes_off_does_not_drop_her() {
    let mut s = beside(60, 100., DOCK);
    s.g.cat.elapsed_ms += 1080.;
    s.snowy_step();
    let last = s.at();
    s.g.snow.set_dock(None);
    s.snowy_step();
    assert!(s.at()[1] < last[1], "{last:?} -> {:?}", s.at());
}

#[test]
fn the_hand_can_take_her_before_during_and_after_either_leap() {
    for down in [false, true] {
        for ms in [0, 950, 1070, 1200, 1400, 1530, 1700, 2400] {
            let mut s = at_vault(down, ms);
            let offset = s.g.press();
            s.g.drag(offset, 650., 760.);
            assert_eq!(s.step(), Carried);
            s.g.desk.release(s.g.cat.elapsed_ms / 1000.);
            assert_eq!(s.step(), Land);
            s.until(Stand);
            assert_eq!(s.at(), [650., DOCK.y]);
        }
    }
}

#[test]
fn a_missing_or_moving_box_ends_the_walk_but_not_a_leap() {
    for (i, ms) in [0, 1000, 1070, 1190, 1430, 1650, 2300]
        .into_iter()
        .enumerate()
    {
        let mut s = at_vault(i % 2 == 0, ms);
        let flying = s.g.cat.schedule.vault_airborne();
        if i % 3 == 0 {
            s.g.desk.set_cozy_box(false);
        } else {
            s.hold_box([900., 810.]);
            if i % 3 == 1 {
                s.g.desk.release(1.);
            }
        }
        let mut last = s.at();
        for _ in 0..210 {
            let state = s.step();
            assert!(distance(last, s.at()) < 18.);
            assert!(!matches!(state, Hop | Startled | Start | Walk));
            if flying && last[1] != 913. && last[1] != 982. {
                assert_eq!(state, Vault);
            }
            last = s.at();
            if state == Sit {
                break;
            }
        }
        assert_eq!(s.g.cat.state, Sit);
    }
}

#[test]
fn a_changed_support_takes_her_from_the_last_drawn_position() {
    for (i, dock) in [
        None,
        Some(Rect::new(440., 913., 632., 69.)),
        Some(Rect::new(245., 913., 1022., 69.)),
        Some(Rect::new(335., 935., 842., 47.)),
        Some(Rect::new(335., 891., 842., 91.)),
        Some(Rect::new(395., 913., 842., 69.)),
    ]
    .into_iter()
    .enumerate()
    {
        for ms in [800, 1070, 1260, 1470, 1720] {
            let mut s = at_vault(i % 2 == 0, ms);
            s.snowy_step();
            let last = s.at();
            // On the ground the usual rules hold.
            let flying = s.g.cat.schedule.vault_airborne();
            s.g.snow.set_dock(dock);
            let state = s.snowy_step();
            assert!(
                !flying || distance(last, s.at()) <= 1.,
                "{dock:?} {ms} {state:?} {last:?} -> {:?}",
                s.at()
            );
            for _ in 0..115 {
                s.snowy_step();
            }
            let [x, y] = s.g.cat.drawing.uniforms.anchor.map(f64::from);
            let ground = dock
                .filter(|d| (d.x..=d.x + d.width).contains(&x))
                .map_or(SCREEN[1], |d| d.y);
            assert_eq!(y, ground, "{dock:?} {ms}");
            assert!(!matches!(s.g.cat.state, Vault | Land));
        }
    }
}

#[test]
fn a_screen_that_changes_under_a_leap_does_so_too() {
    for (down, width) in [(false, 1728.), (false, 1440.), (true, 1728.), (true, 1440.)] {
        let mut s = at_vault(down, 1260);
        let last = s.at();
        s.g.cat.rebind_display(SCREEN[0], width);
        s.g.desk.fit(width, SCREEN[1]);
        s.g.snow = Snow::new(width as f32, SCREEN[1] as f32, DENSITIES[0].1, 30.);
        let dock = Rect::new((width - DOCK.width) / 2., DOCK.y, DOCK.width, DOCK.height);
        s.g.snow.set_dock(Some(dock));
        assert_eq!(s.step(), Land, "{down} {width}");
        assert!(distance(last, s.at()) <= 1., "{down} {width}");
    }
}

#[test]
fn a_small_change_in_tile_size_still_leaves_a_way_across() {
    for ms in [500, 1150, 1400, 2000] {
        let mut s = at_vault(false, ms);
        s.g.snow.set_dock(Some(Rect::new(335., 916.5, 842., 65.5)));
        s.until(Stand);
        assert_eq!(s.at(), [387., 916.5]);
        peer(&mut s);
        s.until(Vault);
        s.until(Sleep);
        assert!(s.in_box());
    }
}

#[test]
fn an_app_that_opens_on_the_way_does_not_stop_her() {
    // The Dock grows or shrinks by a tile at both ends.
    for by in [28., -28.] {
        let dock = grown(by);
        for (down, state, ms) in [
            (false, Walk, 0),
            (false, Peer, 1200),
            (false, Vault, 700),
            (true, Walk, 0),
            (true, Peer, 1200),
            (true, Vault, 700),
        ] {
            let x = if down { 900. } else { 160. };
            let mut s = scene(30, x, 1380., DOCK);
            s.until(SitToStand);
            s.until(state);
            for _ in 0..ms * 30 / 1000 {
                assert_eq!(s.step(), state);
            }
            let mut last = s.at();
            s.g.snow.set_dock(Some(dock));
            for _ in 0..60 {
                let now = s.step();
                assert!(!matches!(now, Land | Sit), "{by} {state:?} {now:?}");
                assert!(distance(last, s.at()) < 18.);
                last = s.at();
            }
            let mut seen = vec![];
            for _ in 0..200 {
                s.g.cat.elapsed_ms += 450.;
                let now = s.step();
                if seen.last() != Some(&now) {
                    seen.push(now);
                }
                if now == Sleep && s.in_box() {
                    break;
                }
            }
            assert!(s.in_box(), "{by} {down} {state:?} {seen:?} {:?}", s.at());
        }
    }
}

/// The Dock with room for one more app at each end.
fn grown(by: f64) -> Rect {
    Rect::new(DOCK.x - by, DOCK.y, DOCK.width + 2. * by, DOCK.height)
}

#[test]
fn a_dock_that_grows_on_her_last_steps_sends_her_round_over_it() {
    for gap in [130., 140., 150., 178.] {
        let mut s = scene(30, 1450., 1177. + gap, DOCK);
        s.until(Walk);
        s.g.snow.set_dock(Some(grown(28.)));
        let mut seen = vec![];
        for _ in 0..60 * 30 {
            let state = s.step();
            if seen.last() != Some(&state) {
                seen.push(state);
            }
            if s.in_box() {
                break;
            }
        }
        let starts = seen.iter().filter(|&&state| state == Start).count();
        assert!(s.in_box() && starts <= 3, "{gap} {seen:?} {:?}", s.at());
    }
}

#[test]
fn a_dock_that_grows_under_her_at_once_sends_her_round_over_it() {
    // It is there at once when its tiles get smaller too.
    for by in [28., 42., 56.] {
        let mut s = scene(30, 1450., 1307., DOCK);
        s.until(Walk);
        s.until(Stand);
        s.g.snow
            .set_dock(Some(Rect::new(335. - by, 918., 842. + 2. * by, 64.)));
        for _ in 0..60 * 30 {
            s.step();
            if s.in_box() {
                break;
            }
        }
        assert!(s.in_box(), "{by} {:?} {:?}", s.g.cat.state, s.at());
    }
}

#[test]
fn a_dock_that_moves_a_little_does_not_keep_her_looking() {
    let mut s = scene(30, 1450., 1327., DOCK);
    s.until(Peer);
    for i in 0..5 * 30 {
        s.g.snow.set_dock(Some(grown(f64::from(i / 10 % 2))));
        assert_ne!(s.step(), Stand, "{i}");
    }
    assert!(s.in_box());
}

#[test]
fn with_the_dock_right_behind_her_she_still_goes_to_the_box() {
    let mut s = scene(30, 1230., 1370., DOCK);
    s.g.snow.set_dock(Some(grown(28.)));
    let mut seen = vec![];
    while seen.last() != Some(&Settle) {
        let state = s.step();
        if seen.last() != Some(&state) {
            seen.push(state);
        }
        assert!(!matches!(state, Loaf | Turn), "{seen:?} {:?}", s.at());
    }
}

#[test]
fn a_dock_that_grows_before_she_leaps_out_leaves_her_beside_it() {
    let _ = testing::require_cat_frames!();
    for by in [0., 28., 42., 56.] {
        let mut s = scene(30, 100., 215., DOCK);
        s.idle = IDLE;
        s.until(HopOut);
        for _ in 0..20 {
            assert_eq!(s.step(), HopOut);
        }
        let dock = grown(by);
        s.g.snow.set_dock(Some(dock));
        let mut last = s.at();
        let leaves = dock.x - 215. - 40. >= 70.;
        for _ in 0..120 {
            let state = s.step();
            assert!(distance(last, s.at()) < 12., "{by} {state:?}");
            clears_edge(&s, dock);
            last = s.at();
            if matches!(state, Stretch | Sit) {
                break;
            }
        }
        assert_eq!(s.g.cat.schedule.in_box(), !leaves, "{by} {last:?}");
        let ground = if leaves { SCREEN[1] } else { s.seat()[1] };
        assert!((last[1] - ground).abs() < 1e-3, "{by} {last:?}");
    }
}

#[test]
fn a_smaller_display_during_either_leap() {
    for down in [true, false] {
        for ms in [1080, 1300, 1490] {
            let mut s = at_vault(down, ms);
            s.g.cat.rebind_display(SCREEN[0], 756.);
            s.g.snow = Snow::new(756., 491., DENSITIES[0].1, 30.);
            s.g.desk.fit(756., 491.);
            for _ in 0..90 {
                s.step();
                let [x, y] = s.at();
                assert!(x <= 756. && y <= 491.);
            }
            assert_eq!(s.at()[1], 491.);
        }
    }
}

#[test]
fn a_visit_or_plow_ends_the_trip_after_the_paws_come_down() {
    use effects_core::visit::{Arrival, Plan};
    for visitor in [true, false] {
        for ms in [100, 980, 1090, 1320, 1480, 1650] {
            let mut s = at_vault(false, ms);
            let launched = ms > 1060;
            if visitor {
                s.visit = Plan::new(SCREEN, Some(DOCK), &[], None, Arrival::Invited)
                    .unwrap()
                    .start();
            } else {
                s.start();
            }
            let mut reactions = vec![];
            for _ in 0..240 {
                let state = s.step();
                if reactions.last() != Some(&state) {
                    reactions.push(state);
                }
                if matches!(state, Alarm | Sit | Startled) {
                    break;
                }
            }
            assert_eq!(
                s.at()[1],
                if launched { 913. } else { 982. },
                "{reactions:?}"
            );
            assert!(!reactions.contains(&Hop));
            if visitor {
                assert!(reactions.contains(&Sit), "{reactions:?}");
            } else if launched {
                assert!(reactions.contains(&Alarm), "{reactions:?}");
            }
        }
    }
}

#[test]
fn no_departure_under_reduce_motion() {
    let mut s = scene(30, 190., RIGHT, DOCK);
    s.g.snow.set_reduce_motion(true);
    for _ in 0..60 {
        s.g.cat.elapsed_ms += 990.;
        let state = s.step();
        assert!(!matches!(state, Vault | Peer | SitToStand | Walk));
    }
    assert_eq!(s.g.cat.state, Sleep);
}

#[test]
fn a_box_in_the_way_leaves_her_on_the_dock() {
    let mut s = scene(30, 900., 215., DOCK);
    s.step();
    for _ in 0..60 {
        s.g.cat.elapsed_ms += 990.;
        assert!(!matches!(s.step(), Vault | Peer | SitToStand | Walk));
    }
    assert_eq!(s.g.cat.state, Sleep);
    assert_eq!(s.at(), [900., DOCK.y]);
}

#[test]
fn the_box_can_go_away_on_the_long_walk_or_while_she_looks() {
    for ms in [0., 10000., 20000., 30000.] {
        let mut s = at_vault(false, 1900);
        s.until(Walk);
        s.g.cat.elapsed_ms += ms;
        assert_eq!(s.step(), Walk);
        if ms == 30000. {
            peer(&mut s);
        }
        let at = s.at();
        s.g.desk.set_cozy_box(false);
        assert_eq!(s.step(), Stand);
        s.until(Sit);
        assert!(distance(at, s.at()) <= 0.5);
    }
}

#[test]
fn a_frame_gap_can_span_both_landings_and_the_hop_into_the_box() {
    let mut s = at_vault(false, 1200);
    s.g.cat.elapsed_ms += 120_000.;
    assert_eq!(s.snowy_step(), Sleep);
    assert!(s.in_box());
}
