//! Manual 3D Metal capture of two independent desktop cat schedules for studio review.
use super::*;
use effects_core::cat::{CatSchedule, Event, Input, Surface};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const FLOW_SCALE: usize = 3;
const STAGE_W: usize = WIDTH * FLOW_SCALE;
const STAGE_H: usize = HEIGHT * FLOW_SCALE;
const STAGE_BYTES: usize = STAGE_W * STAGE_H * 4;
const CROP_W: usize = 360;
const CROP_H: usize = 240;
const CROP_X0: usize = 292;
const CROP_Y0: usize = STAGE_H - CROP_H;

const DEFAULT_SECONDS: usize = 56;
const DEFAULT_SEED_GINGER: u64 = 197;
const DEFAULT_SEED_BLACK: u64 = 778;

const INPUT: Input = Input {
    surface: Surface {
        floor: [0., WIDTH as f64],
        dock: None,
        turn_margin: 48.,
    },
    idle: IDLE,
    reduced: false,
};

struct SceneSpec {
    name: &'static str,
    coat: CatCoat,
    seed: u64,
    pet_during_groom: bool,
}

struct SceneSummary {
    seated_count: usize,
    glances: usize,
    pet_at_ms: Option<u64>,
    pet_beat: Option<Beat>,
    post_pet_state: Option<State>,
    log: String,
}

fn env_u64(key: &str, default: u64) -> u64 {
    match std::env::var(key) {
        Ok(val) if !val.is_empty() => val
            .parse()
            .unwrap_or_else(|err| panic!("invalid {key}={val:?}: {err}")),
        _ => default,
    }
}

fn is_seated_action(beat: Beat) -> bool {
    matches!(beat, Beat::Wash | Beat::Scratch | Beat::Preen | Beat::Watch)
}

fn is_grooming(beat: Beat) -> bool {
    matches!(beat, Beat::Wash | Beat::Preen)
}

fn extract_and_verify_crop(
    pixels: &[u8],
    zero_top: &[u8],
    zero_left: &[u8],
    zero_right: &[u8],
    crop: &mut Vec<u8>,
    label: &str,
    n: usize,
) {
    let top_bytes = CROP_Y0 * STAGE_W * 4;
    assert!(
        pixels[..top_bytes] == *zero_top,
        "{label} frame {n}: non-zero pixel above crop"
    );
    crop.clear();
    let left_bytes = CROP_X0 * 4;
    let row_bytes = CROP_W * 4;
    let right_start = (CROP_X0 + CROP_W) * 4;
    for y in CROP_Y0..CROP_Y0 + CROP_H {
        let row = &pixels[y * STAGE_W * 4..(y + 1) * STAGE_W * 4];
        assert!(
            row[..left_bytes] == *zero_left,
            "{label} frame {n}: non-zero pixel left of crop at y={y}"
        );
        assert!(
            row[right_start..] == *zero_right,
            "{label} frame {n}: non-zero pixel right of crop at y={y}"
        );
        crop.extend_from_slice(&row[left_bytes..left_bytes + row_bytes]);
    }
    let (edges, over) = effects_render::premultiplied_check(crop);
    assert!(
        edges > 100 && over == 0,
        "{label} frame {n}: premultiplied check failed (edges={edges}, over={over})"
    );
}

fn record_scene(spec: &SceneSpec, frames: usize, out_dir: &Path) -> SceneSummary {
    let mut stage = Stage::new([WIDTH, HEIGHT], FLOW_SCALE, FPS, None);
    resident(&stage, spec.coat, CatTiming::desktop());
    let mut schedule = CatSchedule::new(spec.seed, ANCHOR_X, CatTiming::desktop());

    let bgra_path = out_dir.join(format!("{}.bgra", spec.name));
    let mut out = BufWriter::new(std::fs::File::create_new(&bgra_path).unwrap());

    let mut log = String::new();
    writeln!(
        log,
        "=== {} ({:?}, seed={}, pet={}) ===",
        spec.name, spec.coat, spec.seed, spec.pet_during_groom
    )
    .unwrap();

    let mut prev_state = (State::Sit, Phase::Hold);
    let mut prev_beat: Option<Beat> = None;
    let mut beat_start_ms = 0u64;
    let mut pet_start: Option<(u64, Beat)> = None;
    let mut seen_pet = false;
    let mut post_pet_state = None;
    let mut seated_count = 0usize;
    let mut glances = 0usize;
    let zero_top = vec![0u8; CROP_Y0 * STAGE_W * 4];
    let zero_left = vec![0u8; CROP_X0 * 4];
    let zero_right = vec![0u8; (STAGE_W - CROP_X0 - CROP_W) * 4];
    let mut crop = Vec::with_capacity(CROP_W * CROP_H * 4);

    for n in 0..frames {
        let now_ms = (n * 1000 / FPS) as u64;
        // Continue stroking at 500 ms intervals, inside the 700 ms sway window.
        let stroke = pet_start.is_some_and(|(t0, _)| {
            [200, 700, 1200, 1700, 2200]
                .iter()
                .any(|offset| n == ((t0 + offset) as usize * FPS) / 1000)
        });
        let events = stroke.then_some(Event::Petted);
        let mut frame = schedule.update(now_ms, INPUT, events.as_slice());
        if spec.pet_during_groom
            && pet_start.is_none()
            && let Some((beat, beat_ms)) = frame.beat
        {
            let groom_hit =
                (16_000..=44_000).contains(&now_ms) && is_grooming(beat) && beat_ms >= 2800.0;
            let fallback_hit = now_ms >= 38_000 && is_seated_action(beat) && beat_ms >= 2000.0;
            if groom_hit || fallback_hit {
                pet_start = Some((now_ms, beat));
                writeln!(
                    log,
                    "  {:5.2}s [EVENT] Event::Petted mid-{beat:?} ({:.2}s into beat)",
                    now_ms as f64 / 1000.,
                    beat_ms / 1000.
                )
                .unwrap();
                frame = schedule.update(now_ms, INPUT, &[Event::Petted]);
            }
        }

        let cur_state = (frame.state, frame.stage);
        if cur_state != prev_state {
            writeln!(
                log,
                "  {:5.2}s [STATE] {:?} ({:?}) -> {:?} ({:?})",
                now_ms as f64 / 1000.,
                prev_state.0,
                prev_state.1,
                cur_state.0,
                cur_state.1
            )
            .unwrap();
            if frame.state == State::Petted {
                seen_pet = true;
            } else if seen_pet && post_pet_state.is_none() {
                post_pet_state = Some(frame.state);
            }
            prev_state = cur_state;
        }

        let cur_beat = frame.beat.map(|(b, _)| b);
        if cur_beat != prev_beat {
            if let Some(prev) = prev_beat
                && is_seated_action(prev)
            {
                writeln!(
                    log,
                    "  {:5.2}s [END]   {prev:?} ({:.2}s..{:.2}s, {:.2}s)",
                    now_ms as f64 / 1000.,
                    beat_start_ms as f64 / 1000.,
                    now_ms as f64 / 1000.,
                    (now_ms - beat_start_ms) as f64 / 1000.
                )
                .unwrap();
            }
            if let Some(beat) = cur_beat {
                beat_start_ms = now_ms;
                if is_seated_action(beat) {
                    seated_count += 1;
                    writeln!(
                        log,
                        "  {:5.2}s [BEAT]  {beat:?} start",
                        now_ms as f64 / 1000.
                    )
                    .unwrap();
                } else if beat == Beat::HeadGlance {
                    glances += 1;
                    writeln!(
                        log,
                        "  {:5.2}s [SMALL] HeadGlance ({:+.2})",
                        now_ms as f64 / 1000.,
                        frame.glance
                    )
                    .unwrap();
                } else {
                    writeln!(log, "  {:5.2}s [SMALL] {beat:?}", now_ms as f64 / 1000.).unwrap();
                }
            }
            prev_beat = cur_beat;
        }

        stage.scene.with_cat(|cat| {
            let drawing = &mut cat.unwrap().drawing;
            drawing.update(&frame, ANCHOR_Y);
            drawing
                .preview_frame()
                .expect("unexpected vector fallback during 3D flow capture");
        });
        stage.draw(&[]);
        let (w, pixels) = stage.target.front_pixels();
        assert_eq!((w, pixels.len()), (STAGE_W, STAGE_BYTES));
        extract_and_verify_crop(
            &pixels,
            &zero_top,
            &zero_left,
            &zero_right,
            &mut crop,
            spec.name,
            n,
        );
        out.write_all(&crop).unwrap();
    }

    if let Some(prev) = prev_beat
        && is_seated_action(prev)
    {
        let end_ms = (frames * 1000 / FPS) as u64;
        writeln!(
            log,
            "  {:5.2}s [END]   {prev:?} (open at clip end, {:.2}s..{:.2}s)",
            end_ms as f64 / 1000.,
            beat_start_ms as f64 / 1000.,
            end_ms as f64 / 1000.
        )
        .unwrap();
    }

    out.flush().unwrap();
    SceneSummary {
        seated_count,
        glances,
        pet_at_ms: pet_start.map(|(t, _)| t),
        pet_beat: pet_start.map(|(_, b)| b),
        post_pet_state,
        log,
    }
}

#[test]
#[ignore = "manual Metal capture of two cat schedules, requires MISTLE_FLOW_DIR and about 1.2 GB"]
fn natural_desktop_flow_film() {
    let captures_dir = source();
    assert!(
        captures_dir.is_dir(),
        "missing 3D cat captures directory: {}",
        captures_dir.display()
    );

    let out_dir = std::env::var_os("MISTLE_FLOW_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .expect("set MISTLE_FLOW_DIR to an empty output directory");
    std::fs::create_dir_all(&out_dir).unwrap();
    assert!(
        out_dir.read_dir().unwrap().next().is_none(),
        "use an empty directory for MISTLE_FLOW_DIR"
    );

    let seconds = env_u64("MISTLE_FLOW_SECONDS", DEFAULT_SECONDS as u64) as usize;
    assert!(
        (40..=60).contains(&seconds),
        "MISTLE_FLOW_SECONDS must be in 40..=60, got {seconds}"
    );
    let frames = seconds * FPS;

    let seed_ginger = env_u64("MISTLE_FLOW_SEED_GINGER", DEFAULT_SEED_GINGER);
    let seed_black = env_u64("MISTLE_FLOW_SEED_BLACK", DEFAULT_SEED_BLACK);
    assert_ne!(
        seed_ginger, seed_black,
        "two scenes must use distinct seeds"
    );

    let specs = [
        SceneSpec {
            name: "ginger",
            coat: CatCoat::Ginger,
            seed: seed_ginger,
            pet_during_groom: false,
        },
        SceneSpec {
            name: "black",
            coat: CatCoat::Black,
            seed: seed_black,
            pet_during_groom: true,
        },
    ];

    let mut timeline = String::new();
    writeln!(
        timeline,
        "Mistle natural desktop flow capture: {frames} frames ({seconds}.0s @ {FPS}fps), crop {CROP_W}x{CROP_H} (Metal {STAGE_W}x{STAGE_H} @{FLOW_SCALE}x)"
    )
    .unwrap();
    writeln!(timeline, "captures: {}", captures_dir.display()).unwrap();

    let mut total_seated = 0usize;
    let mut total_glances = 0usize;
    for spec in &specs {
        let summary = record_scene(spec, frames, &out_dir);
        total_seated += summary.seated_count;
        total_glances += summary.glances;
        timeline.push_str(&summary.log);
        if spec.pet_during_groom {
            assert!(
                summary.pet_at_ms.is_some(),
                "{} never triggered petting during grooming (seed={})",
                spec.name,
                spec.seed
            );
            writeln!(
                timeline,
                "  summary: seated={}, glances={}, pet={:?} ({:?}) -> {:?}\n",
                summary.seated_count,
                summary.glances,
                summary.pet_at_ms,
                summary.pet_beat,
                summary.post_pet_state
            )
            .unwrap();
        } else {
            writeln!(
                timeline,
                "  summary: seated={}, glances={}\n",
                summary.seated_count, summary.glances
            )
            .unwrap();
        }
    }

    assert!(
        total_seated >= 3,
        "expected at least 3 seated behaviors across scenes, got {total_seated}"
    );
    assert!(
        total_glances >= 1,
        "expected small head glances across scenes, got {total_glances}"
    );

    std::fs::write(out_dir.join("timeline.txt"), &timeline).unwrap();
    std::fs::write(
        out_dir.join("meta.env"),
        format!(
            "FRAMES={frames}\nFPS={FPS}\nSECONDS={seconds}\nCROP_W={CROP_W}\nCROP_H={CROP_H}\nSCALE={FLOW_SCALE}\nSEED_GINGER={seed_ginger}\nSEED_BLACK={seed_black}\n"
        ),
    )
    .unwrap();
    print!("{timeline}");
}
