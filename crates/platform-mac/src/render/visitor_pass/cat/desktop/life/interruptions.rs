//! Interrupt the displayed gesture through the desktop scheduler, then read back Metal.
use super::*;
use effects_core::cat::{CatSchedule, Event, Input, Surface};

const CUT: usize = 9;
const FRAMES: usize = CUT + FPS + 1;
const ROW: usize = OUT_WIDTH * 4;
const INPUT: Input = Input {
    surface: Surface {
        floor: [0., WIDTH as f64],
        dock: None,
        turn_margin: 48.,
    },
    idle: IDLE,
    reduced: false,
};

fn schedule(beat: Beat, duration: u64) -> (CatSchedule, u64) {
    // Isolate the requested action without relying on a particular random draw.
    let mut timing = CatTiming::desktop();
    for entry in &mut timing.beats {
        if entry.beat != beat {
            entry.states = &[];
        }
    }
    let mut clock = CatSchedule::new(17, ANCHOR_X, timing);
    let start = clock.update(0, INPUT, &[]).next_change_ms.unwrap();
    assert_eq!(clock.update(start, INPUT, &[]).beat, Some((beat, 0.)));
    // The last frame on screen before the event is the exact midpoint.
    let mid = start + duration / 2;
    (clock, mid - ((CUT - 1) * 1000 / FPS) as u64)
}

fn draw(stage: &mut Stage, frame: &CatFrame<'_>, lift: usize) -> Vec<u8> {
    stage.scene.with_cat(|cat| {
        let drawing = &mut cat.unwrap().drawing;
        drawing.update(frame, ANCHOR_Y - lift as f32);
        drawing.preview_frame().expect("missing capture");
    });
    stage.draw(&[]);
    let (width, pixels) = stage.target.front_pixels();
    assert_eq!((width, pixels.len()), (OUT_WIDTH, OUT_BYTES));
    pixels
}

#[test]
fn black_cat_interruptions_on_metal() {
    use State::*;
    let path = std::env::var_os("MISTLE_INTERRUPTS_BGRA").filter(|p| !p.is_empty());
    testing::require_cat_frames!(path.is_some());
    let mut out = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let mut stage = Stage::new([WIDTH, HEIGHT], SCALE, FPS, None);
    resident(&stage, CatCoat::Black, CatTiming::desktop());
    let neutral = draw(&mut stage, &seated(0., None), 0);
    let feet = floor_columns(&neutral);
    let split = floor_split(&feet);
    // Probe the interior of each print to exclude antialiased edges.
    let cores = feet.windows(3).filter(|w| w[2] == w[0] + 2).map(|w| w[1]);
    let actions = [
        (Event::Pressed, Sit, Phase::Hold, Sit),
        (Event::Petted, Petted, Phase::Clip, Petted),
        (Event::PickedUp, Carried, Phase::Clip, Dangle),
    ];
    for (beat, duration, _) in TAKES {
        for (event, state, phase, target) in actions {
            let (mut clock, start) = schedule(beat, duration);
            let mut previous = Vec::new();
            let mut jump_to_rest = 0;
            let mut reached = false;
            for n in 0..FRAMES {
                let now = start + (n * 1000 / FPS) as u64;
                let elapsed = n.saturating_sub(CUT);
                // Continue the stroke so the pet reaches its hold instead of exiting.
                let input = (n == CUT || state == Petted && elapsed == 6).then_some(event);
                let f = clock.update(now, INPUT, input.as_slice());
                let label = format!("{beat:?} -> {state:?} frame {n}");
                if n < CUT {
                    assert_eq!(f.beat.unwrap().0, beat, "{label}");
                } else if n == CUT {
                    assert_eq!((f.state, f.stage, f.beat), (state, phase, None), "{label}");
                }
                let lift = if state == Carried { elapsed } else { 0 };
                let pixels = draw(&mut stage, &f, lift);
                if let Some(writer) = &mut out {
                    writer.write_all(&pixels).unwrap();
                }
                let contact = floor_columns(&pixels);
                if lift > 0 {
                    assert!(contact.is_empty(), "{label}: still grounded");
                } else if n != CUT || state != Carried {
                    // Only the scratching hind paw and washing forepaw may leave the floor.
                    for x in cores.clone() {
                        let raised = if x < split { Beat::Scratch } else { Beat::Wash };
                        if beat != raised || n + 1 == FRAMES {
                            assert!(contact.contains(&x), "{label}: lost contact at {x}");
                        }
                    }
                }

                // Compare in the moving hand's coordinates. Pickup removes just
                // the contact shadow in the bottom four rows on the first frame.
                let body = &pixels[(HEIGHT / 2 - lift) * SCALE * ROW..];
                if n == CUT {
                    let end = body.len() - if state == Carried { 4 * ROW } else { 0 };
                    assert!(body[..end] == previous[..end], "{label}: pose changed");
                    jump_to_rest = silhouette_and_diff(&pixels, &neutral).1;
                } else if n > CUT {
                    let change = silhouette_and_diff(body, &previous).1;
                    assert!(change < jump_to_rest, "{label}: abrupt change {change}");
                    reached |= state == Sit && pixels == neutral;
                }
                previous.clear();
                previous.extend_from_slice(body);
                if n + 1 == FRAMES {
                    assert_eq!(f.state, target, "{label}");
                    if state != Sit {
                        // Compare the held pose with the same frame reached from rest.
                        draw(&mut stage, &seated(0., None), 0);
                        reached = pixels == draw(&mut stage, &f, lift);
                    }
                }
            }
            assert!(reached, "{beat:?} -> {state:?}: missed {target:?} pose");
        }
    }
    if let Some(mut writer) = out {
        writer.flush().unwrap();
        let count = TAKES.len() * actions.len();
        println!("Black BGRA {OUT_WIDTH}x{OUT_HEIGHT} {FPS} Hz, {count} x {FRAMES}, event {CUT}");
    }
}
