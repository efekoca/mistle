use super::*;

fn quiet_desktop(sit_ms: Ms, loaf_ms: Ms) -> CatSchedule {
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [sit_ms; 2];
    timing.loaf_to_lie_down = [loaf_ms; 2];
    for beat in &mut timing.beats {
        beat.states = &[];
        beat.working_states = &[];
    }
    CatSchedule::new(17, 500., timing)
}

fn seated_desktop(facing: Facing, sit_ms: Ms) -> CatSchedule {
    let mut cat = quiet_desktop(sit_ms, 60_000);
    cat.facing = facing;
    cat.update(0, WORK, &[]);
    cat
}

fn loaf_desktop(facing: Facing, loaf_ms: Ms) -> (CatSchedule, Ms) {
    let mut cat = quiet_desktop(10_000, loaf_ms);
    cat.facing = facing;
    cat.update(0, WORK, &[]);
    let entry = cat.timing.clip(Loaf).duration[0];
    let hold_at = 10_000 + entry;
    let f = cat.update(hold_at, WORK, &[]);
    assert_eq!((f.state, f.stage, f.facing), (Loaf, Stage::Hold, facing));
    (cat, hold_at)
}

#[test]
fn working_sit_glances_follow_screen_direction_on_both_facings_and_close_cleanly() {
    let duration = CatTiming::desktop().beats[Beat::HeadGlance as usize].duration[0];
    let gap = CatTiming::desktop().beat_gap;
    assert_eq!(duration, 1200);

    for facing in [Facing::Right, Facing::Left] {
        for (input_dir, expected_screen) in [
            (-0.8_f32, -0.8_f32),
            (0.75, 0.75),
            (-1.5, -1.0),
            (1.5, 1.0),
            (-0.22, -0.22),
            (0.22, 0.22),
        ] {
            let mut cat = seated_desktop(facing, 45_000);
            let start = 1000;
            let expected_glance = expected_screen * facing.sign() as f32;
            let f = cat.update_with_attention(start, WORK, &[], None, Some(input_dir));
            assert_eq!((f.state, f.stage, f.facing), (Sit, Stage::Hold, facing));
            assert_eq!(f.beat, Some((Beat::HeadGlance, 0.)));
            assert_eq!(f.glance, expected_glance);
            assert_eq!(f.glance * facing.sign() as f32, expected_screen);
            assert_eq!(f.next_change_ms, Some(start + duration));

            // A second attention request while active is ignored without queueing.
            let mid = cat.update_with_attention(start + 500, WORK, &[], None, Some(-input_dir));
            assert_eq!(mid.beat, Some((Beat::HeadGlance, 500.)));
            assert_eq!(mid.glance, expected_glance);
            assert_eq!(mid.next_change_ms, Some(start + duration));

            let tail = cat.update(start + duration - 1, WORK, &[]);
            assert_eq!(tail.beat, Some((Beat::HeadGlance, (duration - 1) as f64)));

            let done = cat.update_with_attention(start + duration, WORK, &[], None, Some(-0.9));
            assert_eq!((done.state, done.beat), (Sit, None));
            assert_eq!(done.next_change_ms, Some(45_000));

            // Ready/beat_gap applies after the working glance finishes.
            assert_eq!(
                cat.update_with_attention(start + duration + gap - 1, WORK, &[], None, Some(-0.9))
                    .beat,
                None
            );
            let again =
                cat.update_with_attention(start + duration + gap, WORK, &[], None, Some(-0.9));
            assert_eq!(again.beat, Some((Beat::HeadGlance, 0.)));
            assert_eq!(again.glance, -0.9 * facing.sign() as f32);

            // Jumping straight past the end of a working glance also closes it cleanly.
            let jumped = cat.update(start + 3 * duration + gap, WORK, &[]);
            assert_eq!((jumped.state, jumped.beat), (Sit, None));
        }
    }

    // Automatic HeadGlance remains forbidden during WORK after an attention glance finishes.
    let mut live = CatSchedule::new(17, 500., CatTiming::desktop());
    live.update(0, WORK, &[]);
    assert_eq!(
        live.update_with_attention(1000, WORK, &[], None, Some(0.8))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );
    assert_eq!(live.update(2200, WORK, &[]).beat, None);
    let mut at = 2200;
    while at < 500_000 {
        let f = live.update(at, WORK, &[]);
        assert_ne!(f.beat.map(|(b, _)| b), Some(Beat::HeadGlance));
        at = f.next_change_ms.unwrap();
    }
}

#[test]
fn center_attention_and_loaf_hold_slow_blink_without_touching_glance() {
    let slow = CatTiming::desktop().beats[Beat::SlowBlink as usize].duration[0];
    let gap = CatTiming::desktop().beat_gap;
    assert_eq!(slow, 1050);

    // Center threshold in Sit/Hold triggers SlowBlink in both WORK and IDLE.
    for input in [WORK, IDLE] {
        for dir in [0.0_f32, -0.0, 0.219, -0.219] {
            let mut cat = seated_desktop(Facing::Left, 45_000);
            let before_glance = cat.beats.glance;
            let f = cat.update_with_attention(1000, input, &[], None, Some(dir));
            assert_eq!(f.beat, Some((Beat::SlowBlink, 0.)));
            assert_eq!(f.glance, before_glance);
            assert_eq!(f.next_change_ms, Some(1000 + slow));
            assert_eq!(cat.update(1000 + slow, input, &[]).beat, None);
            assert_eq!(
                cat.update_with_attention(1000 + slow + gap - 1, input, &[], None, Some(0.9))
                    .beat,
                None
            );
            assert_eq!(
                cat.update_with_attention(1000 + slow + gap, input, &[], None, Some(0.9))
                    .beat,
                Some((Beat::HeadGlance, 0.))
            );
        }
    }

    // Loaf/Clip and Loaf/Exit reject attention; Loaf/Hold always plays SlowBlink on any side.
    for facing in [Facing::Right, Facing::Left] {
        let mut clip_cat = quiet_desktop(10_000, 60_000);
        clip_cat.facing = facing;
        clip_cat.update(0, WORK, &[]);
        let folding = clip_cat.update_with_attention(10_500, WORK, &[], None, Some(0.8));
        assert_eq!(
            (folding.state, folding.stage, folding.beat),
            (Loaf, Stage::Clip, None)
        );

        for dir in [-0.9_f32, 0.0, 0.9] {
            let (mut cat, hold_at) = loaf_desktop(facing, 60_000);
            let before_glance = cat.beats.glance;
            let f = cat.update_with_attention(hold_at + 500, WORK, &[], None, Some(dir));
            assert_eq!(
                (f.state, f.stage, f.beat),
                (Loaf, Stage::Hold, Some((Beat::SlowBlink, 0.)))
            );
            assert_eq!(f.glance, before_glance);
            assert_eq!(f.next_change_ms, Some(hold_at + 500 + slow));
            assert_eq!(cat.update(hold_at + 500 + slow, WORK, &[]).beat, None);
        }

        let (mut exiting, hold_at) = loaf_desktop(facing, 60_000);
        let f = exiting.update_with_attention(
            hold_at + 500,
            IDLE,
            &[Event::HesperStart],
            None,
            Some(0.0),
        );
        assert_eq!((f.state, f.stage, f.beat), (Loaf, Stage::Exit, None));
        assert_eq!(
            exiting
                .update_with_attention(hold_at + 700, IDLE, &[], None, Some(0.0))
                .beat,
            None
        );
    }

    // Non-finite directions are safely ignored.
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut cat = seated_desktop(Facing::Right, 45_000);
        let before_rng = cat.rng.0;
        let before_glance = cat.beats.glance;
        let f = cat.update_with_attention(1000, WORK, &[], None, Some(bad));
        assert_eq!(
            (f.beat, f.glance, cat.rng.0),
            (None, before_glance, before_rng)
        );
    }
}

#[test]
fn primary_interactions_lanes_snow_sleep_and_seated_beats_are_never_broken() {
    // Same-frame direct events win cleanly without mutating glance.
    for (input, event, expected_state) in [
        (WORK, Event::Pressed, Sit),
        (WORK, Event::Petted, Petted),
        (WORK, Event::PickedUp, Carried),
        (WORK, Event::BallNear(ball(550.)), Bat),
        (WORK, Event::BallContact { id: 9, speed: 300. }, Startled),
        (IDLE, Event::HesperStart, SitFront),
        (WORK, Event::HesperStart, Sit),
        (WORK, Event::PlowPassing(true), Sit),
        (IDLE, Event::SnowAccumulated, Shake),
        (WORK, Event::SnowAccumulated, Sit),
    ] {
        let mut cat = seated_desktop(Facing::Right, 45_000);
        let before_glance = cat.beats.glance;
        let f = cat.update_with_attention(1000, input, &[event], None, Some(-0.8));
        assert_eq!(f.state, expected_state, "{event:?}");
        assert_eq!(f.beat, None, "{event:?}");
        assert_eq!(f.glance, before_glance, "{event:?}");
    }

    // Ongoing Hesper / Plow / Carried / Petted / Sleep reject attention.
    let mut plow_cat = seated_desktop(Facing::Right, 45_000);
    plow_cat.update(500, WORK, &[Event::PlowPassing(true)]);
    assert_eq!(
        plow_cat
            .update_with_attention(1000, WORK, &[], None, Some(0.8))
            .beat,
        None
    );
    assert_eq!(
        plow_cat
            .update_with_attention(1500, WORK, &[Event::PlowPassing(false)], None, Some(0.8))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );

    let mut hesper_cat = seated_desktop(Facing::Right, 45_000);
    hesper_cat.update(500, IDLE, &[Event::HesperStart]);
    let front_hold = 500 + hesper_cat.timing.clip(SitFront).duration[0];
    let f = hesper_cat.update_with_attention(front_hold + 100, IDLE, &[], None, Some(0.8));
    assert_eq!((f.state, f.stage, f.beat), (SitFront, Stage::Hold, None));

    // Active working HeadGlance yields immediately to Petted, PickedUp, BallNear, Startle.
    for (event, expected_state) in [
        (Event::Petted, Petted),
        (Event::PickedUp, Carried),
        (Event::BallNear(ball(550.)), Bat),
        (Event::BallContact { id: 3, speed: 300. }, Startled),
    ] {
        let mut cat = seated_desktop(Facing::Right, 45_000);
        assert_eq!(
            cat.update_with_attention(1000, WORK, &[], None, Some(-0.8))
                .beat,
            Some((Beat::HeadGlance, 0.))
        );
        let f = cat.update_with_attention(1200, WORK, &[event], None, Some(0.8));
        assert_eq!((f.state, f.beat), (expected_state, None), "{event:?}");
    }

    // Active seated life action (Wash/Scratch/Preen/Watch) and its 650 ms retreat reject attention.
    let mut life = CatSchedule::new(17, 500., CatTiming::desktop());
    let mut at = 0;
    let seated_beat = loop {
        let f = life.update(at, IDLE, &[]);
        if let Some((b @ (Beat::Wash | Beat::Scratch | Beat::Preen | Beat::Watch), _)) = f.beat {
            break b;
        }
        at = f.next_change_ms.unwrap();
        assert!(at < 15_000);
    };
    let mid = life.update_with_attention(at + 1000, IDLE, &[], None, Some(0.8));
    assert_eq!(mid.beat, Some((seated_beat, 1000.)));
    let cancelled = life.update_with_attention(at + 1200, IDLE, &[Event::Pressed], None, Some(0.8));
    assert_eq!(cancelled.beat, None);
    assert_eq!(
        life.update_with_attention(
            at + 1200 + SEATED_RETREAT_MS - 1,
            IDLE,
            &[],
            None,
            Some(0.8),
        )
        .beat,
        None
    );

    // FallingSnow: CatchFlake wins when eligible; otherwise attention works during snowfall.
    let mut flake = quiet_desktop(45_000, 60_000);
    flake.update(0, IDLE, &[]);
    let f = flake.update_with_attention(3250, IDLE, &[Event::FallingSnow], None, Some(0.8));
    assert_eq!(f.beat, Some((Beat::CatchFlake, 0.)));
    assert_eq!(
        flake
            .update_with_attention(5000, IDLE, &[Event::FallingSnow], None, Some(-0.8))
            .beat,
        Some((Beat::CatchFlake, 1750.))
    );
    let mut snowy_work = seated_desktop(Facing::Right, 45_000);
    assert_eq!(
        snowy_work
            .update_with_attention(4000, WORK, &[Event::FallingSnow], None, Some(0.7))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );
    // Accumulated snow deferred during WORK still lets attention run on later WORK frames.
    let mut dusted_work = seated_desktop(Facing::Right, 45_000);
    assert_eq!(
        dusted_work
            .update_with_attention(1000, WORK, &[Event::SnowAccumulated], None, Some(0.7))
            .beat,
        None
    );
    assert_eq!(
        dusted_work
            .update_with_attention(2000, WORK, &[], None, Some(0.7))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );

    // Sleep is never woken or interrupted by attention.
    let mut sleeper = quiet_desktop(5000, 5000);
    sleeper.update(0, WORK, &[]);
    let sleep_at = 5000
        + sleeper.timing.clip(Loaf).duration[0]
        + 5000
        + sleeper.timing.clip(LieDown).duration[0];
    let asleep = sleeper.update_with_attention(sleep_at + 1000, WORK, &[], None, Some(0.8));
    assert_eq!(
        (asleep.state, asleep.stage, asleep.beat),
        (Sleep, Stage::Hold, None)
    );
}

#[test]
fn hold_remaining_time_deadlines_overlap_deferral_and_rng_are_preserved() {
    // Remaining Sit/Hold time boundary: 1199 skips, 1200 plays and keeps exact Sit -> Loaf deadline.
    let mut short_sit = seated_desktop(Facing::Right, 10_000);
    assert_eq!(
        short_sit
            .update_with_attention(8801, WORK, &[], None, Some(0.8))
            .beat,
        None
    );
    let mut exact_sit = seated_desktop(Facing::Right, 10_000);
    let f = exact_sit.update_with_attention(8800, WORK, &[], None, Some(0.8));
    assert_eq!(f.beat, Some((Beat::HeadGlance, 0.)));
    assert_eq!(f.next_change_ms, Some(10_000));
    assert_eq!(
        exact_sit.update(9999, WORK, &[]).beat,
        Some((Beat::HeadGlance, 1199.))
    );
    let loaf = exact_sit.update(10_000, WORK, &[]);
    assert_eq!(
        (loaf.state, loaf.stage, loaf.beat),
        (Loaf, Stage::Clip, None)
    );

    // Remaining Loaf/Hold time boundary: 1049 skips, 1050 plays and keeps exact Loaf -> LieDown deadline.
    let (mut short_loaf, hold_at) = loaf_desktop(Facing::Right, 10_000);
    let lie_at = hold_at + 10_000;
    assert_eq!(
        short_loaf
            .update_with_attention(lie_at - 1049, WORK, &[], None, Some(0.8))
            .beat,
        None
    );
    let (mut exact_loaf, hold_at) = loaf_desktop(Facing::Right, 10_000);
    let lie_at = hold_at + 10_000;
    let f = exact_loaf.update_with_attention(lie_at - 1050, WORK, &[], None, Some(0.8));
    assert_eq!(f.beat, Some((Beat::SlowBlink, 0.)));
    assert_eq!(f.next_change_ms, Some(lie_at));
    let lie = exact_loaf.update(lie_at, WORK, &[]);
    assert_eq!(
        (lie.state, lie.stage, lie.beat),
        (LieDown, Stage::Clip, None)
    );

    // Overlapping scheduled beat defers cleanly; colliding same-beat does not double-fire or draw RNG.
    let mut overlap = CatSchedule::new(17, 500., CatTiming::desktop());
    for b in &mut overlap.timing.beats {
        b.states = &[];
        b.working_states = &[];
    }
    overlap.timing.beats[Beat::Blink as usize].working_states = &[Sit];
    overlap.timing.beats[Beat::Blink as usize].interval = [5000; 2];
    overlap.timing.beats[Beat::Blink as usize].working = Some([5000; 2]);
    overlap.timing.beats[Beat::SlowBlink as usize].working_states = &[Sit];
    overlap.timing.beats[Beat::SlowBlink as usize].interval = [8000; 2];
    overlap.timing.beats[Beat::SlowBlink as usize].working = Some([8000; 2]);
    overlap.update(0, WORK, &[]);
    let rng_after_init = overlap.rng.0;

    // Attention HeadGlance covers Blink at 5000 -> Blink defers to 4500 + 1200 + 450 = 6150.
    assert_eq!(
        overlap
            .update_with_attention(4500, WORK, &[], None, Some(0.7))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );
    assert_eq!(overlap.update(5700, WORK, &[]).beat, None);
    assert_eq!(overlap.rng.0, rng_after_init);
    assert_eq!(overlap.update(6149, WORK, &[]).beat, None);
    assert_eq!(
        overlap.update(6150, WORK, &[]).beat,
        Some((Beat::Blink, 0.))
    );
    assert_eq!(overlap.update(6300, WORK, &[]).beat, None);
    let rng_after_blink = overlap.rng.0;

    // Attention SlowBlink covers scheduled SlowBlink at 8000 -> no back-to-back SlowBlink at 9000, 0 RNG.
    assert_eq!(
        overlap
            .update_with_attention(7500, WORK, &[], None, Some(0.0))
            .beat,
        Some((Beat::SlowBlink, 0.))
    );
    assert_eq!(overlap.update(8550, WORK, &[]).beat, None);
    assert_eq!(overlap.rng.0, rng_after_blink);
    assert_ne!(
        overlap.update(9000, WORK, &[]).beat.map(|(b, _)| b),
        Some(Beat::SlowBlink)
    );

    // update_with_drop and update_with_attention(..., None) stay bit-for-bit identical.
    let mut a = CatSchedule::new(99, 500., CatTiming::desktop());
    let mut b = CatSchedule::new(99, 500., CatTiming::desktop());
    for t in (0..=180_000).step_by(333) {
        assert_eq!(
            a.update_with_drop(t, IDLE, &[], None),
            b.update_with_attention(t, IDLE, &[], None, None)
        );
    }
}

#[test]
fn reduced_motion_classic_2d_pause_and_work_idle_switches_preserve_invariants() {
    let work_reduced = Input {
        reduced: true,
        ..WORK
    };

    // 2D classic and Reduce Motion completely ignore attention (including RNG and glance).
    for (desktop_motion, input) in [
        (false, WORK),
        (false, IDLE),
        (true, REDUCED),
        (true, work_reduced),
    ] {
        let timing = if desktop_motion {
            CatTiming::desktop()
        } else {
            CatTiming::default()
        };
        let mut reference = CatSchedule::new(42, 500., CatTiming::default());
        let mut probed = CatSchedule::new(42, 500., timing);
        if desktop_motion {
            reference.set_desktop_motion(true);
        }
        for t in (0..=60_000).step_by(250) {
            let dir = (t % 1000 == 0).then_some(if (t / 1000) % 2 == 0 { 0.8 } else { 0.0 });
            let left = reference.update_with_drop(t, input, &[], None);
            let right = probed.update_with_attention(t, input, &[], None, dir);
            assert_eq!(
                left, right,
                "desktop={desktop_motion} reduced={}",
                input.reduced
            );
            assert_eq!(reference.rng.0, probed.rng.0);
        }
    }

    // Switching to Reduce Motion mid-working-HeadGlance cancels it in both WORK+reduced and REDUCED.
    for reduced_input in [work_reduced, REDUCED] {
        let mut cat = CatSchedule::new(17, 500., CatTiming::desktop());
        cat.update(0, WORK, &[]);
        assert_eq!(
            cat.update_with_attention(1000, WORK, &[], None, Some(0.8))
                .beat,
            Some((Beat::HeadGlance, 0.))
        );
        let f = cat.update(1300, reduced_input, &[]);
        assert_eq!((f.state, f.beat), (Sit, None));
        assert!(f.next_change_ms.unwrap() >= 1300 + cat.timing.beat_gap);
    }

    // Switching from 3D to 2D mid-attention cancels working HeadGlance and Loaf SlowBlink cleanly.
    let mut to_2d = seated_desktop(Facing::Right, 45_000);
    assert_eq!(
        to_2d
            .update_with_attention(1000, WORK, &[], None, Some(0.8))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );
    to_2d.set_desktop_motion(false);
    let f = to_2d.update(1200, WORK, &[]);
    assert_eq!((f.state, f.beat), (Sit, None));

    let (mut loaf_2d, hold_at) = loaf_desktop(Facing::Left, 60_000);
    assert_eq!(
        loaf_2d
            .update_with_attention(hold_at + 500, WORK, &[], None, Some(0.8))
            .beat,
        Some((Beat::SlowBlink, 0.))
    );
    loaf_2d.set_desktop_motion(false);
    assert_eq!(loaf_2d.update(hold_at + 700, WORK, &[]).beat, None);

    // IDLE -> WORK mid-attention-HeadGlance keeps the glance running, then never leaks auto HeadGlance into WORK.
    let mut idle_to_work = CatSchedule::new(17, 500., CatTiming::desktop());
    idle_to_work.update(0, IDLE, &[]);
    assert_eq!(
        idle_to_work
            .update_with_attention(1000, IDLE, &[], None, Some(-0.75))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );
    let mid = idle_to_work.update(1300, WORK, &[]);
    assert_eq!(mid.beat, Some((Beat::HeadGlance, 300.)));
    assert_eq!(idle_to_work.update(2200, WORK, &[]).beat, None);
    let mut at = 2200;
    while at < 300_000 {
        let f = idle_to_work.update(at, WORK, &[]);
        assert_ne!(f.beat.map(|(b, _)| b), Some(Beat::HeadGlance));
        at = f.next_change_ms.unwrap();
    }

    // Automatic IDLE HeadGlance still cancels on IDLE -> WORK (policy unchanged).
    let mut auto = CatSchedule::new(17, 500., CatTiming::desktop());
    for b in &mut auto.timing.beats {
        if b.beat != Beat::HeadGlance {
            b.states = &[];
            b.working_states = &[];
        }
    }
    auto.timing.beats[Beat::HeadGlance as usize].interval = [5000; 2];
    auto.update(0, IDLE, &[]);
    assert_eq!(
        auto.update(5000, IDLE, &[]).beat,
        Some((Beat::HeadGlance, 0.))
    );
    assert_eq!(auto.update(5300, WORK, &[]).beat, None);

    // WORK -> IDLE mid-attention-HeadGlance finishes smoothly and schedules automatic IDLE glances again.
    let mut work_to_idle = CatSchedule::new(17, 500., CatTiming::desktop());
    for b in &mut work_to_idle.timing.beats {
        if b.beat != Beat::HeadGlance {
            b.states = &[];
            b.working_states = &[];
        }
    }
    work_to_idle.timing.sit_to_loaf = [60_000; 2];
    work_to_idle.timing.beats[Beat::HeadGlance as usize].interval = [10_000; 2];
    work_to_idle.update(0, WORK, &[]);
    assert_eq!(
        work_to_idle
            .update_with_attention(1000, WORK, &[], None, Some(0.8))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );
    assert_eq!(
        work_to_idle.update(1500, IDLE, &[]).beat,
        Some((Beat::HeadGlance, 500.))
    );
    assert_eq!(work_to_idle.update(2200, IDLE, &[]).beat, None);
    assert_eq!(
        work_to_idle.update(11_500, IDLE, &[]).beat,
        Some((Beat::HeadGlance, 0.))
    );

    // Pause freezes an active working HeadGlance and ignores attention while paused.
    let mut paused = seated_desktop(Facing::Right, 45_000);
    assert_eq!(
        paused
            .update_with_attention(1000, WORK, &[], None, Some(0.6))
            .beat,
        Some((Beat::HeadGlance, 0.))
    );
    let frozen = paused.update_with_attention(1400, WORK, &[Event::Pause], None, Some(-0.9));
    assert_eq!(frozen.beat, Some((Beat::HeadGlance, 400.)));
    assert_eq!(frozen.next_change_ms, None);
    assert_eq!(
        paused
            .update_with_attention(5000, WORK, &[], None, Some(-0.9))
            .beat,
        Some((Beat::HeadGlance, 400.))
    );
    let resumed = paused.update(10_000, WORK, &[Event::Resume]);
    assert_eq!(resumed.beat, Some((Beat::HeadGlance, 400.)));
    assert_eq!(resumed.next_change_ms, Some(10_800));
    assert_eq!(paused.update(10_800, WORK, &[]).beat, None);
}
