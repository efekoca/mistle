use super::*;
use effects_core::cat::Stage as Phase;
use effects_render::cat::Play;

fn throw(desk: &mut Desk, origin: f64, shot: &str) {
    let (dx, height, vx, vy) = match shot {
        "bat" => (42., 8., -150., 0.),
        "pounce-hug" => (66., 10., -150., -30.),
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

fn frame(state: State, facing: Facing) -> CatFrame<'static> {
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
    let facing = if ms < art::TURN_SWAP[reduced as usize] as f64 {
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

fn gallery(facing: Facing) -> Vec<CatFrame<'static>> {
    let timing = CatTiming::default();
    let mut frames = Vec::new();
    for clip in timing.clips {
        let mut f = frame(clip.state, facing);
        if clip.state == State::Turn {
            if facing == Facing::Left {
                for seated in [false, true] {
                    for reduced in [false, true] {
                        let duration = clip.duration[reduced as usize];
                        let from = if reduced { Facing::Right } else { Facing::Left };
                        for i in 0..((duration + 900) * 60).div_ceil(1000) {
                            let ms = (i as f64 * 1000. / 60. - 450.).clamp(0., duration as f64);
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
                for i in 0..(timing.beats[beat as usize].duration[0] + 450) * 60 / 1000 {
                    let ms = i as f64 * 1000. / 60.;
                    f.beat = (ms >= 450.).then_some((beat, ms - 450.));
                    frames.push(f);
                }
            }
            continue;
        }
        let hold = match clip.state {
            State::Petted => 2 * timing.pet_sway,
            State::Sleep => timing.beats[Beat::SleepSigh as usize].duration[0],
            State::Stand | State::SitFront | State::Loaf | State::Dangle => 650,
            _ => 0,
        };
        for (phase, duration) in [
            (Phase::Clip, clip.duration[0]),
            (Phase::Hold, hold),
            (Phase::Exit, clip.exit[0]),
        ] {
            f.stage = phase;
            for i in 0..(duration * 60).div_ceil(1000) {
                f.local_ms = i as f64 * 1000. / 60.;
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
        24 + usize::from(facing == Facing::Left)
    );
    frames
}

#[test]
fn record() {
    let Some(path) = std::env::var_os("MISTLE_CAT_FRAMES") else {
        return;
    };
    let shot = std::env::var("MISTLE_CAT_SHOT").unwrap();
    let mut out = BufWriter::new(std::fs::File::create(path).unwrap());
    let reduced = shot == "reduced";
    let dock = (shot == "dock").then_some(Rect::new(176., 268., 224., 56.));
    let play = match shot.as_str() {
        "bat" => Some(State::Bat),
        "pounce-hug" => Some(State::Hug),
        "startled" => Some(State::Startled),
        _ => None,
    };
    let mut desk = Desk::new(576., 324., &[]);
    let mut seen = false;
    let coat = match shot.as_str() {
        _ if play.is_some() => CatCoat::Ginger,
        "reduced" | "dock" | "states" | "states-left" => CatCoat::Ginger,
        _ => CatCoat::try_from(shot.clone()).unwrap(),
    };
    let mut stage = Stage::new([576, 324], 2, 60, dock);
    stage.snow.set_reduce_motion(reduced);
    stage.snow.set_wind(WINDS[0].1);
    stage.snow.set_power_scale(0.6);
    let states = match shot.as_str() {
        "states" => Some(gallery(Facing::Right)),
        "states-left" => Some(gallery(Facing::Left)),
        _ => None,
    };
    let count = states.as_ref().map_or(480, Vec::len);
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
    for i in 0..count {
        if dock.is_some() && i == 336 {
            stage.dock = None;
            stage.snow.set_dock(None);
        }
        let working = i >= 360;
        if let Some(expected) = play {
            if i == 0 {
                stage.scene.update_cat(
                    coat,
                    || {
                        Cat::new(
                            17,
                            &stage.snow,
                            CatTiming {
                                pounce_percent: 100,
                                ..CatTiming::default()
                            },
                        )
                    },
                    |_| {},
                );
            }
            stage.scene.with_cat(|resident| {
                let cat = resident.unwrap();
                if i == 60 {
                    throw(&mut desk, f64::from(cat.drawing.uniforms.anchor[0]), &shot);
                }
                stage.snow.step_objects_with_cat(
                    &mut desk,
                    ObjectLayer::Moving,
                    &[],
                    i as f64 / 60.,
                    Some(0),
                    Some(Play {
                        cat,
                        idle: None,
                        visit: &stage.visit,
                        plow: &Plow::default(),
                    }),
                );
                seen |= cat.state() == expected
                    && (expected != State::Hug || desk.grasp_id().is_some());
            });
        } else {
            stage.scene.update_cat(
                coat,
                || stroll(&stage.snow),
                |cat| {
                    if let Some(states) = &states {
                        if i == 0 || states[i].state != states[i - 1].state {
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
        let (width, pixels) = stage.target.front_pixels();
        assert_eq!((width, pixels.len()), (1152, 1152 * 648 * 4));
        out.write_all(&pixels).unwrap();
    }
    out.flush().unwrap();
    if let Some(expected) = play {
        assert!(seen && desk.grasp_id().is_none(), "{expected:?}");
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

mod sheets;
