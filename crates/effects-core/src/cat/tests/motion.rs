use super::*;

#[test]
fn standing_draws_one_deadline_without_polling_and_rechecks_activity() {
    for input in [IDLE, REDUCED] {
        for from in [Stop, Turn, SitToStand, Stretch, Land] {
            let mut delays = Vec::new();
            for seed in 0..16 {
                let mut c = CatSchedule::new(seed, 500., CatTiming::default());
                c.update(0, input, &[]);
                c.state = from;
                c.enter(Stand);
                let [min, max] = match from {
                    Stop => c.timing.after_stop,
                    Turn => c.timing.after_turn,
                    _ => c.timing.stand_hold,
                };
                let f = c.update(0, input, &[]);
                assert_eq!((f.state, f.stage), (Stand, Stage::Hold));
                let end = f.next_change_ms.unwrap();
                assert!((min..=max).contains(&end));
                delays.push(end);
                let f = c.update(end - 1, input, &[]);
                assert_eq!((f.state, f.next_change_ms), (Stand, Some(end)));
                let working = Input {
                    idle: None,
                    ..input
                };
                assert_eq!(c.update(end, working, &[]).state, StandToSit);
                let sit = end + c.timing.clip(StandToSit).duration[input.reduced as usize];
                assert_eq!(c.update(sit, working, &[]).state, Sit);
            }
            assert!(delays.windows(2).any(|w| w[0] != w[1]));
        }
    }
}

#[test]
fn touchdown_and_recovery_follow_the_same_clock_even_on_a_long_fall() {
    for dy in [0., 6., 60., 1200., 2160.] {
        let mut c = cat();
        let land = *c.timing.clip(Land);
        let fall = CatTiming::fall_ms(dy);
        let seconds = fall as f64 / 1000.;
        let gravity = crate::objects::GRAVITY;
        assert!(0.5 * gravity * seconds.powi(2) >= dy);
        if dy >= 60. {
            assert!(0.5 * gravity * (seconds - 0.001).powi(2) < dy);
        }
        let contact = land.markers[0].0[0];
        let f = c.update_with_drop(
            0,
            IDLE,
            &[Event::PickedUp, Event::Dropped { x: 500. }],
            Some([dy, 0.]),
        );
        assert_eq!((f.state, f.next_change_ms), (Land, Some(fall)));
        let f = c.update(fall / 2, IDLE, &[]);
        assert_eq!(f.local_ms, (fall / 2 * contact) as f64 / fall as f64);
        assert!(f.events.is_empty());
        let f = c.update(fall, IDLE, &[]);
        assert_eq!(f.local_ms, contact as f64);
        assert_eq!(
            (f.events[0].cue, f.events[0].at_ms),
            (land.markers[0].1, fall)
        );
        let f = c.update(fall + land.duration[0] - contact, IDLE, &[]);
        assert_eq!((f.state, f.stage, f.local_ms), (Stand, Stage::Hold, 0.));
    }
}

#[test]
fn landing_with_snow_sits_before_shaking_or_quietly_clearing() {
    for input in [IDLE, REDUCED] {
        let mut c = cat();
        c.timing.stroll_percent = 100;
        c.update(
            0,
            input,
            &[
                Event::PickedUp,
                Event::Dropped { x: 500. },
                Event::SnowAccumulated,
            ],
        );
        let mode = input.reduced as usize;
        let f = c.update(c.timing.clip(Land).duration[mode], input, &[]);
        assert_eq!(f.state, Stand);
        let fold = f.next_change_ms.unwrap();
        assert_eq!(c.update(fold, input, &[]).state, StandToSit);
        let f = c.update(fold + c.timing.clip(StandToSit).duration[mode], input, &[]);
        assert_eq!(
            (f.state, f.stage),
            if input.reduced {
                (Sit, Stage::ClearSnow)
            } else {
                (Shake, Stage::Clip)
            }
        );
    }
}

#[test]
fn a_clear_landing_can_continue_into_a_stroll() {
    for input in [IDLE, REDUCED] {
        let mut c = cat();
        c.timing.stroll_percent = 100;
        c.update(0, input, &[Event::PickedUp, Event::Dropped { x: 500. }]);
        let end = c.timing.clip(Land).duration[input.reduced as usize];
        let f = c.update(end, input, &[]);
        assert_eq!(f.state, Stand);
        let resume = f.next_change_ms.unwrap();
        assert_eq!(c.update(resume, input, &[]).state, Start);
    }
}

#[test]
fn snow_waits_for_waking_then_clears_before_the_stroll() {
    for input in [IDLE, REDUCED] {
        let mut c = stroll(500., input);
        let mode = input.reduced as usize;
        let wake = wake_at(mode);
        let sit = wake + c.timing.clip(WakeUp).duration[mode];
        let end = sit
            + if input.reduced {
                c.timing.snow_clear
            } else {
                c.timing.clip(Shake).duration[0]
            };
        assert_eq!(
            c.update(wake - 1000, input, &[Event::SnowAccumulated])
                .state,
            Sleep
        );
        assert_eq!(c.update(wake - 1, input, &[]).state, Sleep);
        assert_eq!(c.update(wake, input, &[]).state, WakeUp);
        let f = c.update(sit, input, &[]);
        assert_eq!(
            (f.state, f.stage),
            if input.reduced {
                (Sit, Stage::ClearSnow)
            } else {
                (Shake, Stage::Clip)
            }
        );
        assert_eq!(c.update(end, input, &[]).state, Yawn);
    }
}

#[test]
fn clearing_keeps_the_remaining_sit_and_loaf_time() {
    for input in [IDLE, REDUCED] {
        let mut c = stroll(500., input);
        let mode = input.reduced as usize;
        let clear = if input.reduced {
            c.timing.snow_clear
        } else {
            c.timing.clip(Shake).duration[0]
        };
        let loaf = c.timing.sit_to_loaf[0] + clear;
        let held = loaf + c.timing.clip(Loaf).duration[mode];
        let lie = held
            + c.timing.loaf_to_lie_down[0]
            + c.timing.clip(Loaf).exit[mode]
            + clear
            + c.timing.clip(Loaf).duration[mode];
        c.update(8000, input, &[Event::SnowAccumulated]);
        assert_eq!(c.update(loaf - 1, input, &[]).state, Sit);
        assert_eq!(c.update(loaf, input, &[]).state, Loaf);
        let working = Input {
            idle: None,
            ..input
        };
        assert_eq!(
            c.update(held + 3000, working, &[Event::SnowAccumulated])
                .stage,
            Stage::Hold
        );
        assert_eq!(c.update(held + 4000, input, &[]).stage, Stage::Exit);
        assert_eq!(c.update(lie - 1, input, &[]).state, Loaf);
        assert_eq!(c.update(lie, input, &[]).state, LieDown);
    }
}
