use super::*;
use effects_core::DENSITIES;
use effects_core::cat::Beat;
use effects_core::visit::{Arrival, Plan};

const IDLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 25_000,
    stale: false,
});
const SIZE: [f64; 2] = [256., 144.];

fn snow() -> Snow {
    Snow::new(256., 144., DENSITIES[0].1, 30.)
}

#[test]
fn horizontal_dock_wins_then_the_remaining_primary_takes_over() {
    let vertical = (144., Some(Rect::new(0., 0., 36., 144.)));
    let bottom = (144., Some(Rect::new(10., 100., 200., 44.)));
    let empty = (144., None);
    assert_eq!(display([vertical, bottom].into_iter()), Some(1));
    assert_eq!(display([vertical, empty].into_iter()), Some(0));
    assert_eq!(display([bottom].into_iter()), Some(0));
    assert_eq!(display(std::iter::empty()), None);
    assert_eq!(action(true, false), Action::Advance);
    assert_eq!(action(true, true), Action::Freeze);
    assert_eq!(action(false, true), Action::Remove);
}

#[test]
fn clipped_dock_must_fit_both_margins_and_cannot_drift_away() {
    let mut snow = snow();
    let dock = |width, y| Some(Rect::new(-10., y, width, 144. - y));
    for (width, fits) in [(105., false), (106., true)] {
        snow.set_dock(dock(width, 96.));
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
        assert_eq!(f.on_dock, fits);
        if fits {
            assert_eq!(f.x, 48.);
            snow.set_dock(dock(width, 100.));
            assert!(
                cat.step(&snow, IDLE, &Visit::default(), &Plow::default())
                    .on_dock
            );
            snow.set_dock(dock(width, 101.));
            assert_eq!(
                cat.step(&snow, IDLE, &Visit::default(), &Plow::default())
                    .state,
                State::Land
            );
        }
    }
}

#[test]
fn a_greeting_reserves_the_cat_and_the_lantern_prompts_one_slow_blink() {
    let snow = snow();
    let mut cat = Cat::new(1, &snow, CatTiming::default());
    let plow = Plow::default();
    cat.step(&snow, IDLE, &Visit::default(), &plow);
    let space = cat.space();
    let mut visit = Plan::new(SIZE, None, &[], None, Arrival::Invited)
        .unwrap()
        .avoid(space, &[], None)
        .start();
    let mut blink = 0;
    let mut watching = false;
    let mut exiting = false;
    let mut raised = false;
    while visit.running() {
        visit.step(1. / 30., SIZE, None, false);
        if let Some([a, b]) = visit.greeting_span() {
            assert!(b <= space.x || a >= space.x + space.width);
        }
        let f = cat.step(&snow, IDLE, &visit, &plow);
        watching |= f.state == State::SitFront;
        exiting |= f.stage == Stage::Exit;
        if visit.lantern_raised() && !raised {
            assert_eq!(f.beat, Some((Beat::SlowBlink, 0.)));
            raised = true;
        }
        blink += usize::from(f.beat == Some((Beat::SlowBlink, 0.)));
        assert!(cat.visible().is_some());
    }
    assert!(watching && exiting && raised);
    assert_eq!(blink, 1);
}

#[test]
fn plow_blocks_waking_only_on_the_same_lane() {
    let mut snow = snow();
    // A 128 pt shelf fits the cat but the truck has to take the floor.
    for (width, same_lane) in [(128., false), (192., true)] {
        snow.set_dock(Some(Rect::new(32., 96., width, 48.)));
        let mut cat = Cat::new(
            1,
            &snow,
            CatTiming {
                sit_to_loaf: [1; 2],
                loaf_to_lie_down: [1; 2],
                sleep_to_wake: [100; 2],
                ..CatTiming::default()
            },
        );
        let visit = Visit::default();
        let mut plow = Plow::default();
        while cat.step(&snow, IDLE, &visit, &plow).state != State::Sleep {}
        plow.start(SIZE, snow.dock());
        for _ in 0..5 {
            cat.step(&snow, IDLE, &visit, &plow);
        }
        assert_eq!(
            cat.state,
            if same_lane {
                State::Sleep
            } else {
                State::WakeUp
            }
        );
        plow.cancel();
        assert_eq!(cat.step(&snow, IDLE, &visit, &plow).state, State::WakeUp);
    }
}
