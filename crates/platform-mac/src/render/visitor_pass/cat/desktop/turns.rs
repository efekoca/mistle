//! Exercise the facing cue and the real frame selector on both sides of a stroll.
use super::*;
use effects_core::cat::{Ball, CatSchedule, Cue, Event, Input, Surface};

fn stroll() -> (CatSchedule, Input, u64) {
    let input = Input {
        surface: Surface {
            floor: [0., 320.],
            dock: None,
            turn_margin: 48.,
        },
        reduced: false,
        idle: IDLE,
    };
    let timing = CatTiming {
        after_turn: [300; 2],
        after_stop: [300; 2],
        stand_hold: [1200; 2],
        walk_stroll: [1000; 2],
        ..CatTiming::desktop()
    };
    let start = timing.clip(State::Land).duration[0];
    let mut schedule = CatSchedule::new(17, 184., timing);
    schedule.update(0, input, &[Event::PickedUp, Event::Dropped { x: 184. }]);
    (schedule, input, start)
}

fn behind(x: f64) -> Event {
    Event::BallNear(Ball {
        id: 7,
        x,
        radius: 8.,
        speed: 80.,
        user_thrown: true,
    })
}

#[test]
fn scheduled_turns_flank_a_stroll_and_a_front_greeting() {
    let path = std::env::var_os("MISTLE_TURN_BGRA");
    testing::require_cat_frames!(path.is_some());
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let mut stage = Stage::new([320, 180], 2, 30, None);
    resident(&stage, CatCoat::Black, CatTiming::default());
    let (mut schedule, input, start) = stroll();
    // A sound behind each shoulder. Withdraw the target before the pivot
    // completes so the resident keeps its posture rather than pouncing.
    let mut states = Vec::new();
    let mut swaps = Vec::new();
    let mut previous = Vec::new();
    let mut indices = Vec::new();
    for n in 0..372 {
        let event = match n {
            15 => Some(behind(114.)),
            20 | 200 => Some(Event::BallGone(7)),
            195 => Some(behind(206.)),
            255 => Some(Event::HesperStart),
            291 => Some(Event::LanternRaised),
            330 => Some(Event::HesperEnd),
            _ => None,
        };
        let f = schedule.update(start + (n * 1000 + 15) / 30, input, event.as_slice());
        let swap = f.events.iter().any(|e| e.cue == Cue::SwapFacing);
        if swap {
            swaps.push((n, f.seated_turn, f.facing));
        }
        if states.last() != Some(&f.state) {
            states.push(f.state);
        }
        stage.scene.with_cat(|cat| {
            let drawing = &mut cat.unwrap().drawing;
            drawing.update(&f, 180.);
            let (index, _) = drawing.preview_frame().unwrap();
            indices.push((
                index,
                f.facing == Facing::Left,
                drawing.uniforms().anchor[0],
            ));
        });
        if recording.is_some() || matches!(f.state, State::Turn | State::SitFront) {
            stage.draw(&[]);
            let (_, pixels) = stage.target.front_pixels();
            let (edges, over) = effects_render::premultiplied_check(&pixels);
            assert!(edges > 100 && over == 0, "{n}");
            if swap {
                let diff: u64 = pixels
                    .iter()
                    .zip(&previous)
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                let area: u64 = pixels.chunks_exact(4).map(|p| u64::from(p[3])).sum();
                assert!(diff < area, "flash at facing cue {n}: {diff}/{area}");
            }
            if let Some(out) = &mut recording {
                out.write_all(&pixels).unwrap();
            }
            previous = pixels;
        }
    }
    use State::*;
    assert_eq!(
        states,
        [
            Stand, Turn, Stand, Start, Walk, Stop, Stand, StandToSit, Sit, Turn, Sit, SitFront, Sit
        ]
    );
    assert_eq!(
        swaps,
        [(33, false, Facing::Left), (219, true, Facing::Right)]
    );
    if let Some(out) = &mut recording {
        out.flush().unwrap();
        println!("Turns {indices:?}");
    }
}

#[test]
fn interrupt_a_stride_before_the_next_footfall() {
    let path = std::env::var_os("MISTLE_STEP_BGRA");
    testing::require_cat_frames!(path.is_some());
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let mut stage = Stage::new([320, 180], 2, 30, None);
    resident(&stage, CatCoat::Black, CatTiming::default());
    for (frame, action, from) in [
        (74, Event::Petted, State::Start),
        (92, Event::Petted, State::Walk),
        (126, Event::Petted, State::Stop),
        (161, Event::Petted, State::StandToSit),
    ] {
        let (mut schedule, input, start) = stroll();
        let mut held_x = None;
        let mut previous = None;
        let mut indices = Vec::new();
        for n in frame - 24..frame + 66 {
            if n == frame - 24 {
                schedule.update(start + 500, input, &[behind(114.)]);
                schedule.update(start + 666, input, &[Event::BallGone(7)]);
            }
            let event = (n == frame).then_some(action);
            let f = schedule.update(start + (n * 1000 + 15) / 30, input, event.as_slice());
            if n == frame - 1 {
                assert_eq!(f.state, from);
            }
            if n == frame {
                assert_eq!(f.state, State::Petted);
                held_x = Some(f.x);
            }
            if let Some(x) = held_x {
                assert!((f.x - x).abs() < 1e-5);
            }
            stage.scene.with_cat(|cat| {
                let drawing = &mut cat.unwrap().drawing;
                drawing.update(&f, 180.);
                let (index, _) = drawing.preview_frame().unwrap();
                if n == frame {
                    assert_eq!(previous, Some(index), "posture jumped from {from:?}");
                }
                previous = Some(index);
                indices.push((
                    index,
                    f.facing == Facing::Left,
                    drawing.uniforms().anchor[0],
                ));
            });
            if recording.is_some() || n >= frame - 1 && n <= frame + 10 {
                stage.draw(&[]);
                let (_, pixels) = stage.target.front_pixels();
                let (edges, over) = effects_render::premultiplied_check(&pixels);
                assert!(edges > 100 && over == 0, "{from:?}, {n}");
                if let Some(out) = &mut recording {
                    out.write_all(&pixels).unwrap();
                }
            }
        }
        if recording.is_some() {
            println!("Step {from:?} {indices:?}");
        }
    }
    if let Some(out) = recording.as_mut() {
        out.flush().unwrap();
    }
}
