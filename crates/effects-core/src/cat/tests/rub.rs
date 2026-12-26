use super::*;

const MAN: Snowman = Snowman {
    id: 4,
    x: 637.,
    radius: 26.,
    ground: 900.,
};
const DOCK: Input = Input {
    surface: Surface {
        dock: Some([100., 900.]),
        ..IDLE.surface
    },
    ..IDLE
};

#[test]
fn an_interrupted_rear_hit_does_not_turn_her_after_a_later_flinch() {
    let mut c = rubbing(1000);
    let at = c.now;
    c.set_snowman(None);
    c.update(at, DOCK, &[]);
    c.update(
        at + 10,
        DOCK,
        &[Event::BallContact {
            id: 7,
            speed: 290.,
            rear: true,
        }],
    );
    c.update(at + 20, DOCK, &[Event::SupportLowered]);
    assert_eq!(c.update(at + 710, DOCK, &[Event::BallGone(7)]).state, Stand);
    let burst = Event::Shattered {
        x: MAN.x,
        dock: true,
        radius: 60.,
        ago: 0,
    };
    assert_eq!(c.update(at + 720, DOCK, &[burst]).state, Startled);
    assert_ne!(c.update(at + 1870, DOCK, &[]).state, Turn);
}

fn ready() -> CatSchedule {
    let mut c = cat();
    c.timing.stroll_percent = 100;
    c.update(0, DOCK, &[]);
    c.update(60_000, DOCK, &[]);
    c.enter(SitToStand);
    c.enter(Stand);
    c.stand_from = Stretch;
    c.set_snowman(Some(MAN));
    c
}

fn rubbing(ms: Ms) -> CatSchedule {
    let mut c = ready();
    c.finish();
    while c.state != Rub {
        c.update(c.next(), DOCK, &[]);
        assert!(c.now < 65_000);
    }
    c.update(c.now + ms, DOCK, &[]);
    assert_eq!(c.state, Rub);
    c
}

#[test]
fn only_a_free_stroll_after_the_first_minute_and_then_a_long_break() {
    let changes: &[fn(&mut CatSchedule)] = &[
        |c: &mut CatSchedule| c.now -= 1,
        |c| c.working = true,
        |c| c.reduced = true,
        |c| c.snow = true,
        |c| c.ball = Some(ball(610.)),
        |c| c.visiting = true,
        |c| c.plow = true,
        |c| c.nap.sleepy = true,
        |c| c.nap.inside = true,
        |c| c.limits[1] = 600.,
        |c| c.set_snowman(None),
        |c| {
            c.set_snowman(Some(Snowman {
                radius: 23.99,
                ..MAN
            }))
        },
        |c| {
            c.set_snowman(Some(Snowman {
                radius: 30.01,
                ..MAN
            }))
        },
        |c| c.set_snowman(Some(Snowman { x: 1001., ..MAN })),
    ];
    for alter in changes {
        let mut c = ready();
        alter(&mut c);
        assert!(!c.visit_snowman());
    }
    for seed in 0..12 {
        let mut c = rubbing(8799);
        c.rng = Random(seed);
        c.update(c.now + 1, DOCK, &[]);
        c.now += 299_999;
        assert!(!c.visit_snowman());
        c.now += 300_001;
        assert!(c.visit_snowman());
        assert_eq!(c.state, Rub);
    }
}

#[test]
fn losing_the_snowman_unwinds_the_take_but_work_only_cancels_the_look() {
    for ms in [100, 2800, 4400, 6100, 8700] {
        for changed in [
            None,
            Some(Snowman { x: 650., ..MAN }),
            Some(Snowman { id: 5, ..MAN }),
        ] {
            let mut c = rubbing(ms);
            let at = c.now;
            c.set_snowman(changed);
            let f = c.update(at, DOCK, &[]);
            assert_eq!(
                (f.state, f.stage, f.local_ms),
                (Rub, Stage::Exit, ms as f64)
            );
            let mut last = ms as f64;
            while c.state == Rub {
                let f = c.update(c.now + 10, DOCK, &[]);
                if f.state == Rub {
                    assert!((f.local_ms - last).abs() <= 40.);
                    last = f.local_ms;
                }
            }
            assert_eq!(c.state, Stand);
            assert!(last.min(8800. - last) <= 40.);
            assert_eq!(c.update(at + 3000, DOCK, &[]).state, Sit);
        }
        let mut c = rubbing(ms);
        let work = Input { idle: None, ..DOCK };
        let end = c.now + 8800 - ms;
        assert_eq!(c.update(c.now, work, &[]).state, Rub);
        assert_eq!(c.update(end - 1, work, &[]).local_ms, 8799.);
        assert_eq!(c.update(end + 2500, work, &[]).state, Sit);
    }
}

#[test]
fn every_part_of_the_rub_yields_to_the_hand_a_hit_the_plow_and_a_lost_dock() {
    let refuge = Refuge {
        leap: 790.,
        reach: 90.,
        side: Facing::Right,
        strokes: 3,
        drop: None,
        boxed: false,
    };
    for ms in [180, 4050, 8420] {
        for (signal, state) in [
            (Event::Petted, Petted),
            (Event::PickedUp, Carried),
            (Event::SupportLowered, Land),
            (
                Event::BallContact {
                    id: 7,
                    speed: 290.,
                    rear: false,
                },
                Startled,
            ),
            (Event::Flee(refuge), Alarm),
            (
                Event::Shattered {
                    x: MAN.x,
                    dock: true,
                    radius: 60.,
                    ago: 0,
                },
                Startled,
            ),
        ] {
            let mut c = rubbing(ms);
            assert_eq!(c.escape_ms(refuge).unwrap()[0], 500);
            let f = c.update(c.now, DOCK, &[signal]);
            assert_eq!((f.state, f.local_ms), (state, 0.), "{ms} {signal:?}");
            assert!(c.rub.goal.is_none() && !c.rub.look);
        }
        let mut c = rubbing(ms);
        assert_eq!(c.update(c.now, IDLE, &[]).state, Land);
        let mut c = rubbing(ms);
        let f = c.update(
            c.now,
            Input {
                reduced: true,
                ..DOCK
            },
            &[],
        );
        assert_eq!((f.stage, f.local_ms), (Stage::Exit, ms as f64));
    }
}

#[test]
fn even_a_fraction_of_a_step_ends_at_the_cheek_distance() {
    for distance in [
        0., 0.23, 3.4, 7.9, 8., 8.4, 15.9, 16., 27.9, 39.95, 40.2, 87.6, 177.8, 425.,
    ] {
        let mut c = ready();
        c.x = 580. - distance;
        let mut last = c.x;
        c.finish();
        while c.state != Rub {
            let f = c.update(c.now + 10, DOCK, &[]);
            assert!(
                (-1e-9..=0.27).contains(&(f.x - last)),
                "{distance} {last} {}",
                f.x
            );
            last = f.x;
            assert!(c.now < 85_000, "{distance} {:?}", c.state);
        }
        assert!((c.x - 580.).abs() <= 0.201, "{distance} {}", c.x);
    }
}

#[test]
fn an_interrupted_approach_ends_where_the_paws_were() {
    for elapsed in [300, 1600, 3400] {
        let mut c = ready();
        c.finish();
        let at = c.now + elapsed;
        let x = c.update(at, DOCK, &[]).x;
        c.set_snowman(None);
        for ms in 0..=3000 {
            let f = c.update(at + ms, DOCK, &[]);
            assert_eq!(f.x, x);
            assert!(matches!(f.state, Stand | StandToSit | Sit));
        }
        assert_eq!(c.state, Sit);
    }
}
