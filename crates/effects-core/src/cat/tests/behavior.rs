use super::*;

fn desktop(seed: u64, hour: u8) -> CatSchedule {
    let mut cat = CatSchedule::new(seed, 500., CatTiming::desktop());
    cat.set_local_hour(hour);
    cat
}

fn seated(frame: &Frame<'_>) -> Option<Beat> {
    let (beat, _) = frame.beat?;
    matches!(beat, Beat::Wash | Beat::Scratch | Beat::Preen | Beat::Watch).then_some(beat)
}

fn first(cat: &mut CatSchedule, mut at: Ms) -> (Ms, Beat) {
    let limit = at + 10_000;
    while at < limit {
        let f = cat.update(at, IDLE, &[]);
        if let Some(beat) = seated(&f) {
            return (at, beat);
        }
        at = f.next_change_ms.unwrap();
    }
    panic!("no seated action by {limit}");
}

#[test]
fn full_desktop_cycles_show_all_four_actions_and_longer_naps_at_night() {
    let run = |hour| {
        let mut cat = desktop(17, hour);
        let mut seen = [0; BEAT_COUNT];
        let mut asleep = 0;
        let mut previous = None;
        let mut at = 0;
        let mut last_end = 0;
        let end = 3 * 3_600_000;
        while at < end {
            let f = cat.update(at, IDLE, &[]);
            let next = f.next_change_ms.unwrap();
            assert!(next > at);
            if f.state == Sleep {
                asleep += next.min(end) - at;
            }
            if let Some(beat) = seated(&f) {
                assert_eq!(
                    (f.state, f.stage, f.beat),
                    (Sit, Stage::Hold, Some((beat, 0.)))
                );
                assert_ne!(previous, Some(beat));
                if previous.is_none() {
                    assert!((4000..10_000).contains(&at));
                } else {
                    assert!(at >= last_end + 10_000);
                }
                previous = Some(beat);
                seen[beat as usize] += 1;
                let duration = match beat {
                    Beat::Wash => 7600,
                    Beat::Scratch => 4400,
                    Beat::Preen => 4800,
                    Beat::Watch => 5200,
                    _ => unreachable!(),
                };
                assert_eq!(next, at + duration);
                assert_eq!(
                    cat.update(next - 1, IDLE, &[]).beat,
                    Some((beat, (duration - 1) as f64))
                );
                let done = cat.update(next, IDLE, &[]);
                assert_eq!((done.state, done.beat), (Sit, None));
                assert!(done.next_change_ms.unwrap() >= next + 450);
                last_end = next;
            }
            at = next;
        }
        for (beat, _) in SEATED_BEATS {
            assert!(seen[beat as usize] > 0, "{hour}h: {beat:?} missing");
        }
        assert!(seen.iter().sum::<i32>() >= 45);
        (asleep, seen[Beat::Watch as usize])
    };
    let (night_sleep, night_watch) = run(2);
    let (day_sleep, day_watch) = run(13);
    assert!(night_sleep > day_sleep);
    assert!(day_watch > night_watch);
}

#[test]
fn hour_and_recent_experience_change_real_choices() {
    let observations = |hour, event: Option<Event>| {
        (0..256)
            .filter(|&seed| {
                let mut cat = desktop(seed, hour);
                cat.timing.loaf_percent = 0;
                cat.update(0, IDLE, event.as_slice());
                first(&mut cat, 0).1 == Beat::Watch
            })
            .count()
    };
    let noon = observations(12, None);
    assert!(observations(1, None) < noon);
    assert!(observations(8, None) > noon);
    assert!(observations(12, Some(Event::Petted)) < noon);
    assert!(observations(12, Some(Event::BallNear(ball(550.)))) > noon);
    let hit = Event::BallContact { id: 3, speed: 300. };
    assert!(observations(12, Some(hit)) > noon);
    let jumps = |hour| {
        (0..256)
            .filter(|&seed| {
                let mut cat = desktop(seed, hour);
                cat.update(0, IDLE, &[Event::BallNear(ball(660.))]);
                cat.update(400, IDLE, &[Event::BallNear(ball(550.))]);
                cat.update(980, IDLE, &[]).state == Pounce
            })
            .count()
    };
    assert!(jumps(18) > jumps(23));
}

#[test]
fn impressions_decay_in_active_time_and_polling_does_not_change_the_result() {
    let mut a = desktop(23, 9);
    let mut b = desktop(23, 9);
    for cat in [&mut a, &mut b] {
        cat.update(0, IDLE, &[Event::BallNear(ball(550.))]);
        cat.update(1200, IDLE, &[Event::Pause]);
        let excited = cat.seated_weight(Beat::Watch);
        cat.update(501_200, IDLE, &[Event::Resume]);
        assert_eq!(cat.seated_weight(Beat::Watch), excited);
        cat.update(541_200, IDLE, &[]);
        assert!(cat.seated_weight(Beat::Watch) < excited);
    }
    for end in (551_200..2_000_000).step_by(10_000) {
        let mut events = vec![];
        for t in (end - 10_000..end).step_by(137) {
            events.extend_from_slice(b.update(t, IDLE, &[]).events);
        }
        let full = a.update(end, IDLE, &[]);
        let sampled = b.update(end, IDLE, &[]);
        events.extend_from_slice(sampled.events);
        assert_eq!(
            full,
            Frame {
                events: &events,
                ..sampled
            }
        );
    }
}

#[test]
fn touch_ball_and_drop_preempt_seated_actions_and_always_land() {
    for (event, state) in [
        (Event::Pressed, Sit),
        (Event::Petted, Petted),
        (Event::BallNear(ball(550.)), Bat),
        (Event::PickedUp, Carried),
    ] {
        let mut cat = desktop(4, 7);
        let (at, _) = first(&mut cat, 0);
        let f = cat.update(at + 2000, IDLE, &[event]);
        assert_eq!((f.state, f.beat), (state, None));
        if state == Carried {
            let drop = at + 4200;
            let f =
                cat.update_with_drop(drop, IDLE, &[Event::Dropped { x: 250. }], Some([1250., 0.]));
            assert_eq!((f.state, f.x), (Land, 250.));
            let fall = CatTiming::fall_ms(1250.);
            assert_eq!(f.next_change_ms, Some(drop + fall));
            cat.update(drop + fall / 2, IDLE, &[]);
            cat.set_desktop_motion(false);
            let classic = cat.update(drop + fall / 2, REDUCED, &[]);
            assert!(classic.events.is_empty() && classic.local_ms < 160.);
            cat.set_desktop_motion(true);
            let restored = cat.update(drop + fall / 2, REDUCED, &[]);
            assert!((restored.local_ms - 230.).abs() < 1.);
            let done = cat.update(drop + fall / 2 + 850, REDUCED, &[]);
            assert_eq!(done.state, Stand);
            let contacts: Vec<_> = done.events.iter().map(|e| e.cue).collect();
            assert_eq!(contacts, [Cue::LandFore, Cue::LandHind]);
        }
    }
}

#[test]
fn hour_changes_leave_classic_and_reduced_schedules_unchanged() {
    for input in [IDLE, REDUCED] {
        let mut reference = if input.reduced {
            desktop(17, 12)
        } else {
            cat()
        };
        let mut other = desktop(17, 2);
        other.set_desktop_motion(input.reduced);
        for at in (0..1_800_000).step_by(500) {
            other.set_local_hour(((at / 60_000) % 24) as u8);
            let events: &[Event] = match at {
                10_000 => &[Event::Petted],
                20_000 => &[Event::BallNear(ball(550.))],
                _ => &[],
            };
            let frame = other.update(at, input, events);
            assert_eq!(seated(&frame), None);
            assert_eq!(frame, reference.update(at, input, events));
        }
    }
}

#[test]
fn snow_waits_for_the_seated_action_but_does_not_restart_the_sit() {
    let mut cat = desktop(2, 13);
    let (at, beat) = first(&mut cat, 0);
    let rest = cat.clock.duration;
    let end = at + cat.timing.beats[beat as usize].duration[0];
    let f = cat.update(at + 1000, IDLE, &[Event::SnowAccumulated]);
    assert_eq!(f.beat, Some((beat, 1000.)));
    assert_eq!(cat.update(end, IDLE, &[]).state, Shake);
    let loaf = rest + cat.timing.clip(Shake).duration[0];
    assert_eq!(cat.update(loaf - 1, IDLE, &[]).state, Sit);
    assert_eq!(cat.update(loaf, IDLE, &[]).state, Loaf);
}

#[test]
fn activity_style_and_motion_changes_clear_the_action_and_keep_rest_deadlines() {
    for (input, classic, lane) in [
        (WORK, false, false),
        (REDUCED, false, false),
        (IDLE, true, false),
        (IDLE, false, true),
    ] {
        let mut cat = desktop(64, 16);
        let (at, last) = first(&mut cat, 0);
        let rest = cat.clock.duration;
        if classic {
            cat.set_desktop_motion(false);
        }
        let event = lane.then_some(Event::PlowPassing(true));
        let f = cat.update(at + 1200, input, event.as_slice());
        assert_eq!((f.state, f.beat), (Sit, None));
        for t in (at + 1300..at + 20_000).step_by(250) {
            assert_eq!(seated(&cat.update(t, input, &[])), None);
        }
        cat.set_desktop_motion(true);
        cat.update(at + 20_000, IDLE, &[Event::PlowPassing(false)]);
        let (again, beat) = first(&mut cat, at + 20_000);
        assert!(again >= at + 24_000);
        assert_ne!(beat, last);
        assert_eq!(cat.update(rest, IDLE, &[]).state, Loaf);
    }
}

#[test]
fn a_delayed_action_must_fit_after_the_previous_beat_and_its_gap() {
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [16_000; 2];
    let mut cat = CatSchedule::new(17, 500., timing);
    cat.update(0, IDLE, &[]);
    let f = cat.update(3250, IDLE, &[Event::FallingSnow]);
    assert_eq!(f.beat, Some((Beat::CatchFlake, 0.)));
    for t in (11_800..16_000).step_by(100) {
        assert_eq!(seated(&cat.update(t, IDLE, &[])), None);
    }
    assert_eq!(cat.update(16_000, IDLE, &[]).state, Loaf);
}

#[test]
fn catch_flake_and_seated_actions_respect_the_seated_interval() {
    // After CatchFlake finishes, the next seated action waits for the normal seated interval.
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [60_000; 2];
    let mut cat = CatSchedule::new(17, 500., timing);
    cat.update(0, IDLE, &[]);
    assert_eq!(cat.update(3249, IDLE, &[Event::FallingSnow]).beat, None);
    let flake = cat.update(3250, IDLE, &[Event::FallingSnow]);
    assert_eq!(flake.beat, Some((Beat::CatchFlake, 0.)));
    let flake_end = 3250 + cat.timing.beats[Beat::CatchFlake as usize].duration[0];
    assert_eq!(cat.update(flake_end, IDLE, &[]).beat, None);
    let mut at = flake_end;
    let next_seated = loop {
        let f = cat.update(at, IDLE, &[]);
        if seated(&f).is_some() {
            break at;
        }
        assert!(at < 60_000, "no seated action followed CatchFlake");
        at = f.next_change_ms.unwrap();
    };
    assert!(
        next_seated >= flake_end + 10_000,
        "seated action started too soon after CatchFlake: {next_seated} vs {flake_end}"
    );

    // In the reverse direction, CatchFlake does not pile onto the back of a seated action,
    // while keeping the 90 s flake cooldown.
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [150_000; 2];
    for b in &mut timing.beats[..Beat::CatchFlake as usize] {
        b.states = &[];
        b.working_states = &[];
    }
    let mut cat = CatSchedule::new(17, 500., timing);
    let (at, beat) = first(&mut cat, 0);
    let end = at + cat.timing.beats[beat as usize].duration[0];
    assert_eq!(cat.update(end, IDLE, &[]).beat, None);
    for probe in [end + cat.timing.beat_gap, end + 5000, end + 9999] {
        assert_eq!(cat.update(probe, IDLE, &[Event::FallingSnow]).beat, None);
    }
    let flake_start = end + 10_000;
    assert_eq!(
        cat.update(flake_start, IDLE, &[Event::FallingSnow]).beat,
        Some((Beat::CatchFlake, 0.))
    );
    let second_flake_ready = flake_start + cat.timing.beats[Beat::CatchFlake as usize].interval[0];
    assert_ne!(
        cat.update(second_flake_ready - 1, IDLE, &[Event::FallingSnow])
            .beat
            .map(|(b, _)| b),
        Some(Beat::CatchFlake)
    );

    // A cancelled seated action also keeps CatchFlake from piling right behind the retreat.
    let mut cat = desktop(17, 12);
    let (at, _) = first(&mut cat, 0);
    let cancel = at + 1000;
    assert_eq!(cat.update(cancel, IDLE, &[Event::Pressed]).beat, None);
    assert_ne!(
        cat.update(cancel + SEATED_RETREAT_MS, IDLE, &[Event::FallingSnow])
            .beat
            .map(|(b, _)| b),
        Some(Beat::CatchFlake)
    );
}

#[test]
fn cancelled_seated_action_waits_for_retreat_without_delaying_input() {
    for (input, event) in [
        (IDLE, Some(Event::Pressed)),
        (WORK, None),
        (REDUCED, None),
        (IDLE, Some(Event::PlowPassing(true))),
    ] {
        let mut timing = CatTiming::desktop();
        let blink = &mut timing.beats[Beat::Blink as usize];
        blink.interval = [2000; 2];
        blink.working = None;
        blink.reduced = None;
        let mut cat = CatSchedule::new(17, 500., timing);
        let (at, _) = first(&mut cat, 0);
        let cancel = at + 2500;
        let f = cat.update(cancel, input, event.as_slice());
        assert_eq!((f.state, f.beat), (Sit, None));
        assert_eq!(f.next_change_ms, Some(cancel + SEATED_RETREAT_MS));
        assert_eq!(
            cat.update(cancel + cat.timing.beat_gap, input, &[]).beat,
            None
        );
        assert_eq!(
            cat.update(cancel + SEATED_RETREAT_MS - 1, input, &[]).beat,
            None
        );
        let resumed = cat.update(cancel + SEATED_RETREAT_MS, input, &[]);
        assert!(resumed.beat.is_some() && seated(&resumed).is_none());
    }

    // Direct user interactions during the 650 ms retreat take effect immediately.
    for (event, expected) in [
        (Event::Petted, Petted),
        (Event::PickedUp, Carried),
        (Event::BallNear(ball(550.)), Bat),
    ] {
        let mut cat = desktop(17, 12);
        let (at, _) = first(&mut cat, 0);
        let cancel = at + 2500;
        assert_eq!(cat.update(cancel, IDLE, &[Event::Pressed]).beat, None);
        assert_eq!(cat.update(cancel + 100, IDLE, &[event]).state, expected);
    }
}

#[test]
fn post_shake_sit_plans_from_remaining_time_and_excludes_last_seated() {
    let shake_after_scratch = |seed: u64, remaining_after_shake: Ms| {
        let mut timing = CatTiming::desktop();
        for b in &mut timing.beats[..Beat::CatchFlake as usize] {
            b.states = &[];
            b.working_states = &[];
        }
        for (beat, _) in SEATED_BEATS {
            if beat != Beat::Scratch {
                timing.beats[beat as usize].states = &[];
            }
        }
        // Leave enough room to play Scratch first, then pin the exact post-Shake remainder.
        timing.sit_to_loaf = [45_000; 2];
        let mut cat = CatSchedule::new(seed, 500., timing);
        let (at, beat) = first(&mut cat, 0);
        assert_eq!(beat, Beat::Scratch);
        let end = at + cat.timing.beats[Beat::Scratch as usize].duration[0];
        for (beat, _) in SEATED_BEATS {
            cat.timing.beats[beat as usize].states = &[Sit];
        }
        cat.clock.duration = end + remaining_after_shake;
        assert_eq!(
            cat.update(at + 1000, IDLE, &[Event::SnowAccumulated]).beat,
            Some((Beat::Scratch, 1000.))
        );
        assert_eq!(cat.update(end, IDLE, &[]).state, Shake);
        let shake_end = end + cat.timing.clip(Shake).duration[0];
        (cat, shake_end)
    };

    // 8850 ms - 450 ms = 8400 ms would only fit Scratch (4400 ms), which is excluded as last_seated.
    let (mut cat, shake_end) = shake_after_scratch(17, 8850);
    let resumed = cat.update(shake_end, IDLE, &[]);
    assert_eq!((resumed.state, resumed.beat), (Sit, None));
    assert_eq!(resumed.next_change_ms, Some(shake_end + 8850));
    assert_eq!(cat.update(shake_end + 8850, IDLE, &[]).state, Loaf);

    // 9500 ms - 450 ms = 9050 ms fits Preen (4800 ms) only if planned within [4000, 4250] ms.
    for seed in 0..32 {
        let (mut cat, shake_end) = shake_after_scratch(seed, 9500);
        let resumed = cat.update(shake_end, IDLE, &[]);
        assert_eq!((resumed.state, resumed.beat), (Sit, None));
        let due = resumed.next_change_ms.unwrap();
        assert!(
            (shake_end + 4000..=shake_end + 4250).contains(&due),
            "seed {seed}: due {due} outside [4000, 4250] after {shake_end}"
        );
        assert_eq!(cat.update(due, IDLE, &[]).beat, Some((Beat::Preen, 0.)));
        assert_eq!(cat.update(shake_end + 9500, IDLE, &[]).state, Loaf);
    }

    // AfterSnow::Loaf and AfterSnow::Yawn must not be consumed while entering Sit after Shake.
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [45_000; 2];
    timing.loaf_to_lie_down = [60_000; 2];
    timing.sleep_to_wake = [180_000; 2];
    let mut cat = CatSchedule::new(17, 500., timing);
    cat.update(0, IDLE, &[]);
    let loaf_hold = 45_000 + cat.timing.clip(Loaf).duration[0];
    let snow_at = loaf_hold + 3000;
    assert_eq!(
        cat.update(snow_at, IDLE, &[Event::SnowAccumulated]).stage,
        Stage::Exit
    );
    let shake_start = snow_at + cat.timing.clip(Loaf).exit[0];
    assert_eq!(cat.update(shake_start, IDLE, &[]).state, Shake);
    let back_to_loaf = shake_start + cat.timing.clip(Shake).duration[0];
    assert_eq!(cat.update(back_to_loaf, IDLE, &[]).state, Loaf);
    let lie_at = back_to_loaf + cat.timing.clip(Loaf).duration[0] + 57_000;
    assert_eq!(cat.update(lie_at - 1, IDLE, &[]).state, Loaf);
    assert_eq!(cat.update(lie_at, IDLE, &[]).state, LieDown);

    let wake = lie_at + cat.timing.clip(LieDown).duration[0] + 180_000;
    assert_eq!(
        cat.update(wake - 1000, IDLE, &[Event::SnowAccumulated])
            .state,
        Sleep
    );
    assert_eq!(cat.update(wake, IDLE, &[]).state, WakeUp);
    let wake_shake = wake + cat.timing.clip(WakeUp).duration[0];
    assert_eq!(cat.update(wake_shake, IDLE, &[]).state, Shake);
    let yawn_at = wake_shake + cat.timing.clip(Shake).duration[0];
    assert_eq!(cat.update(yawn_at, IDLE, &[]).state, Yawn);

    // Switching Shake to ClearSnow under Reduce Motion must keep AfterSnow::Sit(left).
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [45_000; 2];
    let mut cat = CatSchedule::new(17, 500., timing);
    cat.update(0, IDLE, &[]);
    assert_eq!(
        cat.update(2000, IDLE, &[Event::SnowAccumulated]).state,
        Shake
    );
    let mid = 2000 + cat.timing.clip(Shake).duration[0] / 2;
    let cleared = cat.update(mid, REDUCED, &[]);
    assert_eq!((cleared.state, cleared.stage), (Sit, Stage::ClearSnow));
    let clear_end = cleared.next_change_ms.unwrap();
    assert_eq!(cat.update(clear_end, REDUCED, &[]).state, Sit);
    assert_eq!(cat.update(clear_end + 42_999, REDUCED, &[]).state, Sit);
    assert_eq!(cat.update(clear_end + 43_000, REDUCED, &[]).state, Loaf);
}

fn fixed_sit(seed: u64, hour: u8, sit_ms: Ms) -> CatSchedule {
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [sit_ms; 2];
    let mut cat = CatSchedule::new(seed, 500., timing);
    cat.set_local_hour(hour);
    cat
}

fn sit_actions(seed: u64, hour: u8, mut pause: Option<(Ms, Ms)>) -> Vec<(Ms, Ms, Beat)> {
    let mut cat = fixed_sit(seed, hour, 180_000);
    let started = |f: &Frame<'_>| seated(f).filter(|&b| f.beat == Some((b, 0.)));
    let (mut at, mut offset, mut seq) = (0, 0, Vec::new());
    while at < 180_000 + offset {
        let f = cat.update(at, IDLE, &[]);
        assert_eq!(f.state, Sit);
        let next = f.next_change_ms.unwrap();
        if let Some(beat) = started(&f) {
            seq.push((at - offset, next - offset, beat));
        }
        if let Some((at_p, len)) = pause.take_if(|(at_p, _)| next >= *at_p) {
            assert_eq!(cat.update(at_p, IDLE, &[Event::Pause]).next_change_ms, None);
            offset = len;
            let fr = cat.update(at_p + len, IDLE, &[Event::Resume]);
            at = fr.next_change_ms.unwrap();
            if let Some(beat) = started(&fr) {
                seq.push((at_p, at - offset, beat));
            }
        } else {
            at = next;
        }
    }
    seq
}

#[test]
fn seated_actions_reduce_short_loops_without_rigid_rotation() {
    const ACTIONS: [Beat; 4] = [Beat::Wash, Beat::Scratch, Beat::Preen, Beat::Watch];
    let slot = |b| ACTIONS.iter().position(|&x| x == b).unwrap();
    let (mut total, mut counts, mut trans) = (0, [0; 4], [[0; 4]; 4]);
    let (mut triplets, mut aba, mut quads, mut abab) = (0, 0, 0, 0);
    for (hi, hour) in [2, 8, 12, 19].into_iter().enumerate() {
        let before = counts;
        for s in 0..40 {
            let seq = sit_actions(1000 * (hi as u64 + 1) + s, hour, None);
            assert!(seq.len() >= 7);
            total += seq.len();
            for &(_, _, b) in &seq {
                counts[slot(b)] += 1;
            }
            for w in seq.windows(2) {
                assert!(w[0].2 != w[1].2 && w[1].0 >= w[0].1 + 10_000);
                trans[slot(w[0].2)][slot(w[1].2)] += 1;
            }
            triplets += seq.len() - 2;
            aba += seq.windows(3).filter(|w| w[0].2 == w[2].2).count();
            quads += seq.len() - 3;
            let is_abab = |w: &[(Ms, Ms, Beat)]| w[0].2 == w[2].2 && w[1].2 == w[3].2;
            abab += seq.windows(4).filter(|w| is_abab(w)).count();
        }
        assert!(counts.iter().zip(before).all(|(&a, b)| a > b), "{hour}h");
    }
    assert!((160 * 8..=160 * 10).contains(&total));
    assert!(counts.iter().all(|&c| c * 100 >= total * 12));
    assert!((0..4).all(|a| (0..4).all(|b| (trans[a][b] > 0) == (a != b))));
    assert!(aba > 0 && aba * 100 < triplets * 30, "ABA {aba}/{triplets}");
    assert!(abab * 10 < quads, "ABAB {abab}/{quads}");
}

#[test]
fn seated_memory_decays_in_active_time_and_ignores_pauses_and_polling() {
    for (seed, hour) in [(17, 2), (42, 12), (99, 19)] {
        let reference = sit_actions(seed, hour, None);
        let paused = sit_actions(seed, hour, Some((45_000, 600_000)));
        assert_eq!(paused, reference);
        let (mut cat, mut polled, mut active) = (fixed_sit(seed, hour, 180_000), Vec::new(), None);
        for t in (0..180_000).step_by(137) {
            let f = cat.update(t, IDLE, &[]);
            let cur = f.beat.filter(|&(b, _)| seated(&f) == Some(b));
            if let Some((b, e)) = cur.filter(|&(b, _)| active != Some(b)) {
                polled.push((t - e.round() as Ms, b));
            }
            active = cur.map(|(b, _)| b);
        }
        let expected: Vec<_> = reference.iter().map(|&(at, _, b)| (at, b)).collect();
        assert_eq!(polled, expected);
    }
    let third_repeats = |hold_ms: Ms| {
        let mut hits = 0;
        for seed in 1..=256 {
            let mut cat = fixed_sit(seed, 19, 300_000);
            cat.update(0, IDLE, &[Event::PlowPassing(true)]);
            cat.update(72_000, IDLE, &[Event::PlowPassing(false)]);
            let (mut at, mut seen) = (72_000, Vec::new());
            while seen.len() < 3 {
                assert!(at < 300_000, "third seated action missing for seed {seed}");
                let f = cat.update(at, IDLE, &[]);
                let next = f.next_change_ms.unwrap();
                assert!(next > at, "no progress at {at} ms for seed {seed}");
                if let Some(b) = seated(&f).filter(|&b| f.beat == Some((b, 0.))) {
                    seen.push(b);
                    if seen.len() == 2 && hold_ms > 0 {
                        cat.update(next, IDLE, &[Event::PlowPassing(true)]);
                        at = next + hold_ms;
                        cat.update(at, IDLE, &[Event::PlowPassing(false)]);
                        continue;
                    }
                }
                at = next;
            }
            hits += usize::from(seen[0] == seen[2]);
        }
        hits
    };
    let (short, faded) = (third_repeats(0), third_repeats(95_000));
    assert!(short + 15 < faded, "90s decay: {short} vs {faded}");
}

#[test]
fn snowfall_start_triggers_watch_after_delay_once_with_five_minute_cooldown() {
    let watch_ms = CatTiming::desktop().beats[Beat::Watch as usize].duration[0];
    assert_eq!(watch_ms, 5200);

    // Works both when idle (app logic) and while working (user toggle click), with exact deadline jumps.
    for input in [IDLE, WORK] {
        let mut delays = Vec::new();
        for seed in 0..32u64 {
            let mut cat = fixed_sit(seed, 12, 600_000);
            let mut control = fixed_sit(seed, 12, 600_000);
            cat.update(0, input, &[]);
            control.update(0, input, &[]);
            let start = 1000;
            let triggered = cat.update(start, input, &[Event::SnowfallStarted]);
            control.update(start, input, &[Event::SnowfallStarted]);
            assert_eq!(triggered.beat, None);
            let due = triggered
                .next_change_ms
                .expect("pending snow glance deadline");
            let delay = due - start;
            assert!(
                (SNOW_START_DELAY[0]..=SNOW_START_DELAY[1]).contains(&delay),
                "seed {seed} delay {delay} outside 600..=1500 ms"
            );
            delays.push(delay);

            // Repeated SnowfallStarted during the delay does not reschedule or double-play.
            let mid = cat.update(start + 200, input, &[Event::SnowfallStarted]);
            control.update(start + 200, input, &[]);
            assert_eq!(mid.beat, None);
            assert_eq!(mid.next_change_ms, Some(due));

            assert_eq!(cat.update(due - 1, input, &[]).beat, None);
            control.update(due - 1, input, &[]);
            let f = cat.update(due, input, &[]);
            control.update(due, input, &[]);
            assert_eq!(
                (f.state, f.stage, f.beat),
                (Sit, Stage::Hold, Some((Beat::Watch, 0.)))
            );
            assert_eq!(f.next_change_ms, Some(due + watch_ms));

            // Duplicate start while already watching does not re-trigger.
            assert_eq!(
                cat.update(due + 1000, input, &[Event::SnowfallStarted])
                    .beat,
                Some((Beat::Watch, 1000.))
            );
            control.update(due + 1000, input, &[]);
            assert_eq!(cat.update(due + watch_ms, input, &[]).beat, None);
            control.update(due + watch_ms, input, &[]);

            let is_working = input.working(&cat.timing);
            // Toggling snow during the 5-minute cooldown has zero effect compared to control.
            for probe in [
                due + watch_ms + 1000,
                due + 60_000,
                due + SNOW_START_COOLDOWN_MS - 1,
            ] {
                cat.update(probe - 500, input, &[Event::SnowfallStopped]);
                control.update(probe - 500, input, &[]);
                cat.update(probe, input, &[Event::SnowfallStarted]);
                control.update(probe, input, &[]);
                for dt in [0, 600, 1000, 1500, 2000] {
                    let a = cat.update(probe + dt, input, &[]);
                    let b = control.update(probe + dt, input, &[]);
                    assert_eq!(
                        (a.state, a.stage, a.beat, a.next_change_ms),
                        (b.state, b.stage, b.beat, b.next_change_ms),
                        "seed {seed}: cooldown toggle changed schedule at {probe}+{dt}"
                    );
                    if is_working {
                        assert_ne!(a.beat.map(|(beat, _)| beat), Some(Beat::Watch));
                    }
                }
            }

            // Once the 5-minute cooldown elapses, a new snowfall start triggers once again
            // when the cat is sitting idle (no active beat).
            let mut again = due + SNOW_START_COOLDOWN_MS + 10_000;
            cat.update(again - 500, input, &[Event::SnowfallStopped]);
            while cat.update(again, input, &[]).beat.is_some() {
                again += 500;
            }
            let rearmed = cat.update(again, input, &[Event::SnowfallStarted]);
            let next_due = rearmed.next_change_ms.unwrap();
            assert!(
                (SNOW_START_DELAY[0]..=SNOW_START_DELAY[1]).contains(&(next_due - again)),
                "seed {seed} rearmed delay {} outside 600..=1500 ms (beat={:?})",
                next_due - again,
                rearmed.beat
            );
            // Incoming snowflakes during the delay do not hijack the glance into CatchFlake.
            assert_eq!(
                cat.update(again + 300, input, &[Event::FallingSnow]).beat,
                None
            );
            assert_eq!(
                cat.update(next_due, input, &[]).beat,
                Some((Beat::Watch, 0.))
            );
            assert_eq!(cat.update(next_due + watch_ms, input, &[]).beat, None);
        }
        assert!(
            delays.iter().min() < delays.iter().max(),
            "delay should vary naturally across seeds"
        );
    }

    // Deterministic across identical seeds and frame-rate polling (15/30/60 Hz).
    let mut reference = fixed_sit(17, 12, 120_000);
    reference.update(0, WORK, &[]);
    let due = reference
        .update(1000, WORK, &[Event::SnowfallStarted])
        .next_change_ms
        .unwrap();
    for hz in [15u64, 30, 60] {
        let mut polled = fixed_sit(17, 12, 120_000);
        let mut started_at = None;
        for step in 0..(10 * hz) {
            let t = step * 1000 / hz;
            let events: &[Event] =
                if t >= 1000 && started_at.is_none() && (step.saturating_sub(1) * 1000 / hz) < 1000
                {
                    &[Event::SnowfallStarted]
                } else {
                    &[]
                };
            let f = polled.update(t, WORK, events);
            if let Some((Beat::Watch, elapsed)) = f.beat
                && started_at.is_none()
            {
                started_at = Some(t - elapsed.round() as Ms);
            }
        }
        assert_eq!(started_at, Some(due), "{hz} Hz drifted");
    }
}

#[test]
fn snowfall_start_skips_when_not_sitting_idle_or_interrupted() {
    // 1. Non-Sit states skip and never queue a deferred glance when returning to Sit.
    let make_timing = || CatTiming {
        sit_to_loaf: [500; 2],
        loaf_to_lie_down: [500; 2],
        sleep_to_wake: [500; 2],
        walk_stroll: [2000; 2],
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::desktop()
    };
    let mut states_checked = 0usize;
    let mut probe = CatSchedule::new(17, 500., make_timing());
    let mut at = 0;
    while at < 40_000 {
        let f = probe.update(at, IDLE, &[]);
        if matches!(
            f.state,
            Loaf | LieDown | Sleep | WakeUp | Stand | Start | Walk | Stop
        ) {
            let mut copy = CatSchedule::new(17, 500., make_timing());
            let mut t = 0;
            while t < at {
                let step = copy.update(t, IDLE, &[]);
                t = step.next_change_ms.unwrap().min(at);
            }
            assert_eq!(
                copy.update(at, IDLE, &[Event::SnowfallStarted]).state,
                f.state
            );
            for dt in [600, 1000, 1500, 2000] {
                assert_ne!(
                    copy.update(at + dt, IDLE, &[]).beat.map(|(b, _)| b),
                    Some(Beat::Watch),
                    "should skip in {:?}",
                    f.state
                );
            }
            states_checked += 1;
        }
        at = f.next_change_ms.unwrap();
    }
    assert!(states_checked >= 5);

    // 2. Petted, carried, playing with a ball, Hesper, plow, Reduce Motion, and classic 2D skip.
    for (input, classic, setup) in [
        (WORK, false, Some(Event::Petted)),
        (WORK, false, Some(Event::PickedUp)),
        (IDLE, false, Some(Event::BallNear(ball(550.)))),
        (IDLE, false, Some(Event::HesperStart)),
        (IDLE, false, Some(Event::PlowPassing(true))),
        (REDUCED, false, None),
        (IDLE, true, None),
    ] {
        let mut cat = fixed_sit(17, 12, 120_000);
        if classic {
            cat.set_desktop_motion(false);
        }
        cat.update(0, input, &[]);
        if let Some(ev) = setup {
            cat.update(500, input, &[ev]);
        }
        cat.update(1000, input, &[Event::SnowfallStarted]);
        for dt in [600, 900, 1200, 1500, 2000] {
            assert_ne!(
                cat.update(1000 + dt, input, &[]).beat.map(|(b, _)| b),
                Some(Beat::Watch),
                "unexpected watch for setup={setup:?} classic={classic} reduced={}",
                input.reduced
            );
        }
    }

    // 3. Already playing a seated life gesture skips.
    let mut busy = desktop(17, 12);
    let (beat_at, beat) = first(&mut busy, 0);
    let end = beat_at + busy.timing.beats[beat as usize].duration[0];
    busy.update(beat_at + 500, IDLE, &[Event::SnowfallStarted]);
    for dt in [0, 600, 1000, 1500, 2000] {
        let f = busy.update(end + dt, IDLE, &[]);
        assert_ne!(
            f.beat.map(|(b, _)| b),
            Some(Beat::Watch),
            "skipped start must not fire after {beat:?} finishes"
        );
    }

    // 4. Interruptions during the 0.6-1.5 s delay cancel the pending glance.
    for interrupt in [
        Event::SnowfallStopped,
        Event::Pause,
        Event::Pressed,
        Event::Petted,
        Event::PickedUp,
        Event::BallNear(ball(550.)),
    ] {
        let mut cat = fixed_sit(17, 12, 120_000);
        cat.update(0, WORK, &[]);
        let due = cat
            .update(1000, WORK, &[Event::SnowfallStarted])
            .next_change_ms
            .unwrap();
        cat.update(1200, WORK, &[interrupt]);
        if matches!(interrupt, Event::Pause) {
            cat.update(1300, WORK, &[Event::Resume]);
        }
        assert_ne!(
            cat.update(due, WORK, &[]).beat.map(|(b, _)| b),
            Some(Beat::Watch),
            "interrupt {interrupt:?} failed to cancel pending glance"
        );
    }
}

#[test]
fn twenty_four_hour_desktop_schedule_runs_deterministically_without_snowfall_start() {
    let run = |seed| {
        let mut cat = desktop(seed, 12);
        let mut at = 0;
        let end = 24 * 3_600_000;
        let mut states = 0u64;
        let mut watches = 0u64;
        let mut hash = 0u64;
        while at < end {
            let f = cat.update(at, IDLE, &[]);
            let next = f.next_change_ms.unwrap();
            assert!(next > at);
            states += 1;
            watches += u64::from(f.beat == Some((Beat::Watch, 0.)));
            hash = hash
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .wrapping_add((f.state as u64) << 32 | (next - at));
            at = next;
        }
        (states, watches, hash)
    };
    let a = run(17);
    let b = run(17);
    assert_eq!(a, b);
    assert!(a.0 > 1000 && a.1 > 50);
}
