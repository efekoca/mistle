use super::*;
use effects_core::cat::Stage as Phase;

fn throw(desk: &mut Desk, origin: f64, shot: &str) {
    let (dx, height, vx, vy) = match shot {
        "bat" => (42., 8., -150., 0.),
        "pounce-hug" => (66., 10., -150., -30.),
        "pounce-hug-left" => (-66., 10., 150., -30.),
        "startled" => (132., 26., -820., -45.),
        _ => unreachable!(),
    };
    let x = origin + dx;
    let y = 316. - height;
    assert!(desk.add(x));
    assert!(desk.grab([x, 316.], 0.));
    desk.drag([x - vx * 0.07, y - vy * 0.07], 0.1);
    desk.drag([x, y], 0.17);
    desk.release(0.17);
}

pub(super) fn frame(state: State, facing: Facing) -> CatFrame<'static> {
    CatFrame {
        state,
        stage: Phase::Clip,
        local_ms: 0.,
        facing,
        seated_turn: false,
        x: 288.,
        stride: 0.,
        root_scale: 1.,
        glance: 1.,
        travel: 0.,
        on_dock: false,
        reduced: false,
        beat: None,
        events: &[],
        next_change_ms: None,
    }
}

fn turn(from: Facing, seated: bool, reduced: bool, ms: f64) -> CatFrame<'static> {
    let swap = if seated {
        art::SEATED_TURN_SWAP
    } else {
        art::TURN_SWAP
    };
    let facing = if ms < swap[reduced as usize] as f64 {
        from
    } else {
        from.reverse()
    };
    CatFrame {
        local_ms: ms,
        reduced,
        seated_turn: seated,
        ..frame(State::Turn, facing)
    }
}

fn gallery(facing: Facing, fps: u64) -> Vec<CatFrame<'static>> {
    let timing = CatTiming::default();
    let mut frames = Vec::new();
    for clip in timing.clips {
        if matches!(clip.state, State::Carried | State::Dangle | State::Land) {
            continue;
        }
        let mut f = frame(clip.state, facing);
        if clip.state == State::Turn {
            if facing == Facing::Left {
                for seated in [false, true] {
                    for reduced in [false, true] {
                        let duration = clip.for_posture(seated).duration[reduced as usize];
                        let from = if reduced { Facing::Right } else { Facing::Left };
                        for i in 0..((duration + 900) * fps).div_ceil(1000) {
                            let ms =
                                (i as f64 * 1000. / fps as f64 - 450.).clamp(0., duration as f64);
                            frames.push(turn(from, seated, reduced, ms));
                        }
                    }
                }
            }
            continue;
        }
        assert!(art::sample(&f, 0.).is_some(), "{:?}", f.state);
        if f.state == State::Sit {
            f.stage = Phase::Hold;
            for beat in [Beat::SlowBlink, Beat::EarTwitch, Beat::TailSwish] {
                for i in 0..(timing.beats[beat as usize].duration[0] + 450) * fps / 1000 {
                    let ms = i as f64 * 1000. / fps as f64;
                    f.beat = (ms >= 450.).then_some((beat, ms - 450.));
                    frames.push(f);
                }
            }
            continue;
        }
        let hold = match clip.state {
            State::Petted => 2 * timing.pet_sway,
            State::Sleep => timing.beats[Beat::SleepSigh as usize].duration[0],
            State::Stand | State::SitFront | State::Loaf => 650,
            _ => 0,
        };
        for (phase, duration) in [
            (Phase::Clip, clip.duration[0]),
            (Phase::Hold, hold),
            (Phase::Exit, clip.exit[0]),
        ] {
            f.stage = phase;
            for i in 0..(duration * fps).div_ceil(1000) {
                f.local_ms = i as f64 * 1000. / fps as f64;
                if f.state == State::Walk {
                    f.stride = f.local_ms * art::CYCLE / duration as f64;
                }
                if f.state == State::Sleep {
                    f.beat = Some((Beat::SleepSigh, f.local_ms));
                }
                frames.push(f);
            }
        }
    }
    assert_eq!(
        timing
            .clips
            .iter()
            .filter(|clip| frames.iter().any(|f| f.state == clip.state))
            .count(),
        timing.clips.len() - 3 - usize::from(facing == Facing::Right)
    );
    frames
}

#[test]
fn record() {
    let Some(path) = std::env::var_os("MISTLE_CAT_FRAMES") else {
        return;
    };
    let shot = std::env::var("MISTLE_CAT_SHOT").unwrap();
    let fps: usize = std::env::var("MISTLE_CAT_FPS")
        .unwrap_or_else(|_| "30".into())
        .parse()
        .unwrap();
    let mut out = BufWriter::new(std::fs::File::create(path).unwrap());
    let reduced = shot == "reduced";
    let dock = (shot == "dock").then_some(Rect::new(176., 268., 224., 56.));
    let play = match shot.as_str() {
        "bat" => Some(State::Bat),
        "pounce-hug" | "pounce-hug-left" => Some(State::Hug),
        "startled" => Some(State::Startled),
        "shake" | "dusting" => Some(State::Shake),
        "pet" => Some(State::Petted),
        "carry" | "drop-high" | "drop-low" => Some(State::Dangle),
        _ => None,
    };
    let mut desk = Desk::new(576., 324., &[]);
    let mut seen = false;
    let gallery_shot = shot.starts_with("states");
    let states = match shot.as_str() {
        "states" => Some(gallery(Facing::Right, fps as u64)),
        "states-left" => Some(gallery(Facing::Left, fps as u64)),
        _ => chains::sequence(&shot, fps),
    };
    let coat = if play.is_some() || states.is_some() || reduced || dock.is_some() {
        CatCoat::Ginger
    } else {
        CatCoat::try_from(shot.clone()).unwrap()
    };
    let mut stage = Stage::new([576, 324], 2, fps, dock);
    stage.snow.set_reduce_motion(reduced);
    stage.snow.set_wind(WINDS[0].1);
    stage.snow.set_power_scale(0.6);
    let mut quiet_at = usize::MAX;
    let mut timing = CatTiming {
        pounce_percent: 100,
        ..CatTiming::default()
    };
    let count = if play == Some(State::Shake) {
        // The caption and the fixture use the same speed and cut point. Only
        // deposition is accelerated. All motion uses the authored clock.
        let speed: u64 = std::env::var("MISTLE_CAT_SPEED").unwrap().parse().unwrap();
        quiet_at = std::env::var("MISTLE_CAT_QUIET")
            .unwrap()
            .parse::<usize>()
            .unwrap()
            * fps;
        stage
            .snow
            .set_density(DENSITIES[effects_core::DEFAULT_DENSITY].1);
        stage.snow.set_power_scale(0.5);
        timing.snow_fill /= speed;
        let mut tail_ms = timing.clip(State::Shake).duration[0] + 300;
        if shot == "dusting" {
            timing.sit_to_loaf = [4000; 2];
            let loaf = timing.clip(State::Loaf);
            tail_ms += loaf.exit[0] + loaf.duration[0];
        }
        quiet_at + (tail_ms as usize * fps).div_ceil(1000)
    } else if let Some(frames) = &states {
        frames.len()
    } else if dock.is_some() {
        12 * fps
    } else if play.is_some() {
        9 * fps
    } else {
        11 * fps
    };
    if play.is_some() {
        stage
            .scene
            .update_cat(coat, || Cat::new(17, &stage.snow, timing), |_| {});
    }
    assert!(count > 0);
    let seed = [stage.pile(std::array::from_fn(|i| {
        let x = i as f32;
        ((4. + 0.45 * (x * 0.21).cos() + 0.5 * (x * 0.07).sin()) * 256.) as u32
    }))];
    let mut walked = false;
    let mut stopped = false;
    let mut sat = false;
    let mut turned = false;
    let mut landed = false;
    let mut lifted = false;
    let mut pointer = pointer::Pointer::default();
    let point = matches!(play, Some(State::Petted | State::Dangle));
    let mut stood = false;
    let mut time_offset = 0.0f64;
    if shot == "pounce-hug-left" {
        // Initialize anchor, then trigger a seated turn to Left and let it settle back to Sit.
        stage.step_cat_with_idle(&mut desk, 0.0, None);
        stage.scene.with_cat(|resident| {
            let x = f64::from(resident.unwrap().drawing.uniforms.anchor[0]) - 74.;
            assert!(desk.add(x));
            assert!(desk.grab([x, 316.], 0.));
            desk.drag([x + 4.2, 306.], 0.1);
            desk.drag([x, 306.], 0.17);
            desk.release(0.17);
        });
        let mut turned_left = false;
        let mut settled = false;
        let mut k = 1usize;
        while k < 4 * fps {
            let now = k as f64 / fps as f64;
            let state = stage.step_cat_with_idle(&mut desk, now, None);
            if state == State::Turn && !turned_left {
                turned_left = true;
                desk = Desk::new(576., 324., &[]);
            } else if turned_left && state == State::Sit {
                settled = true;
                k += 1;
                break;
            }
            k += 1;
        }
        assert!(turned_left && settled, "pounce-hug-left pre-turn");
        time_offset = k as f64 / fps as f64;
    }
    for i in 0..count {
        if dock.is_some() && i == 8 * fps {
            stage.dock = None;
            stage.snow.set_dock(None);
        }
        let working = i >= if dock.is_some() { 8 * fps } else { 6 * fps };
        if let Some(expected) = play {
            let now = time_offset + i as f64 / fps as f64;
            if point {
                pointer.move_to(&mut stage, &mut desk, &shot, i, fps);
            } else if expected != State::Shake && i == fps {
                stage.scene.with_cat(|resident| {
                    let x = resident.unwrap().drawing.uniforms.anchor[0];
                    throw(&mut desk, f64::from(x), &shot);
                });
            }
            let idle = if i >= quiet_at { IDLE } else { None };
            let state = stage.step_cat_with_idle(&mut desk, now, idle);
            if expected == State::Shake {
                assert!(state != State::Shake || idle.is_some());
                sat |= seen && matches!(state, State::Sit | State::Loaf);
            }
            seen |= state == expected && (expected != State::Hug || desk.grasp_id().is_some());
            lifted |= state == State::Carried;
            landed |= state == State::Land;
            stood |= landed && state == State::Stand;
            sat |= stood && state == State::Sit;
        } else {
            stage.scene.update_cat(
                coat,
                || {
                    if states.is_some() {
                        Cat::new(17, &stage.snow, CatTiming::default())
                    } else {
                        stroll(&stage.snow)
                    }
                },
                |cat| {
                    if let Some(states) = &states {
                        if gallery_shot && (i == 0 || states[i].state != states[i - 1].state) {
                            cat.drawing = Default::default();
                        }
                        cat.drawing.update(&states[i], 324.);
                    } else {
                        let f = cat.step(
                            &stage.snow,
                            if working { None } else { IDLE },
                            &stage.visit,
                            &Plow::default(),
                        );
                        walked |= f.state == State::Walk;
                        stopped |= f.state == State::Stop;
                        sat |= stopped && f.state == State::Sit;
                        turned |= f.state == State::Walk && f.facing == Facing::Left;
                        landed |= f.state == State::Land;
                    }
                },
            );
        }
        stage.draw(if i == 0 { &seed } else { &[] });
        let (width, mut pixels) = stage.target.front_pixels();
        if point {
            pointer.draw(&mut pixels, width);
        }
        assert_eq!((width, pixels.len()), (1152, 1152 * 648 * 4));
        out.write_all(&pixels).unwrap();
    }
    out.flush().unwrap();
    if let Some(expected) = play {
        assert!(seen && desk.grasp_id().is_none(), "{expected:?}");
        if expected == State::Shake {
            assert!(sat);
        }
        if expected == State::Dangle {
            assert!(lifted && landed && sat && !desk.holding());
        }
        if expected == State::Bat {
            assert!(desk.balls().next().unwrap().x > 216.);
        }
    } else if states.is_none() {
        assert!(walked && stopped && sat);
        assert_eq!((turned, landed), (dock.is_some(), dock.is_some()));
    }
    std::fs::write(
        std::env::var_os("MISTLE_CAT_COUNT").unwrap(),
        count.to_string(),
    )
    .unwrap();
}

mod chains;
mod pointer;
mod sheets;
