use super::*;
use effects_core::cat::{Ball, CatSchedule, Event, Input, State::*, Surface};

pub(super) fn sequence(shot: &str, fps: usize) -> Option<Vec<CatFrame<'static>>> {
    let first = match shot {
        "walk-rest" => Start,
        "turn-stand" => Stand,
        "turn-sit" | "shake" => Sit,
        "stretch" => SitToStand,
        _ => return None,
    };
    // Shorten unattended rests only. Keep all bridges and active holds on the real clock.
    let timing = CatTiming {
        sit_to_loaf: [if first == Sit { 60_000 } else { 1200 }; 2],
        loaf_to_lie_down: [400; 2],
        sleep_to_wake: [800; 2],
        rise_percent: 100,
        stroll_percent: 100,
        walk_stroll: [CatTiming::default().clip(Walk).duration[0] * 2; 2],
        ..CatTiming::default()
    };
    let mut schedule = CatSchedule::new(17, if first == Start { 242. } else { 288. }, timing);
    let input = Input {
        surface: Surface {
            floor: [0., 576.],
            dock: None,
            turn_margin: art::REACH,
        },
        reduced: false,
        idle: IDLE,
    };
    let mut frames = Vec::new();
    let mut events = None;
    let mut turns = 0;
    let mut seen = Vec::new();
    for i in 0..fps * 60 {
        let now = (i * 1000 / fps) as u64;
        let f = schedule.update(now, input, events.take().as_slice());
        if frames.is_empty() && f.state != first {
            continue;
        }
        if seen.last() != Some(&f.state) {
            seen.push(f.state);
        }
        frames.push(CatFrame { events: &[], ..f });
        let posed = f.state == first && f.local_ms >= 200.;
        if shot.starts_with("turn-") && posed && turns < 2 {
            events = Some(Event::BallNear(Ball {
                id: 1,
                x: f.x - f.facing.sign() * 70.,
                radius: 8.,
                speed: 80.,
                user_thrown: true,
            }));
            turns += 1;
        } else if f.state == Turn {
            events = Some(Event::BallGone(1));
        } else if shot == "shake" && seen.len() == 1 && f.local_ms >= 600. {
            events = Some(Event::SnowAccumulated);
        }
        let done = match shot {
            "walk-rest" => seen.contains(&Sit) && f.state == Walk && f.local_ms > 600.,
            "stretch" => seen.contains(&Stretch) && f.state == Stand && f.local_ms > 400.,
            "shake" => seen.contains(&Shake) && f.state == Sit && f.local_ms > 600.,
            _ => turns == 2 && f.facing == Facing::Right && posed && f.local_ms > 200.,
        };
        if done {
            if shot == "walk-rest" {
                assert!(
                    seen.windows(5)
                        .any(|s| s == [Walk, Stop, Stand, StandToSit, Sit])
                );
                assert!(seen.contains(&SitToStand));
            }
            if turns != 0 {
                assert_eq!(seen, [first, Turn, first, Turn, first]);
                assert!(frames.iter().any(|f| f.facing == Facing::Left));
            }
            return Some(frames);
        }
    }
    panic!("unfinished {shot} at {fps} Hz: {seen:?}")
}

#[test]
fn review_chains_reach_their_final_pose_at_each_rate() {
    for fps in [15, 30, 60] {
        for shot in ["walk-rest", "turn-stand", "turn-sit", "stretch", "shake"] {
            assert!(!sequence(shot, fps).unwrap().is_empty());
        }
    }
}
