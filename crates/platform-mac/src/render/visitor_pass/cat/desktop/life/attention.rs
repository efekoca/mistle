//! Manual 3D Metal capture of a single ginger cat's pointer attention reactions ("Merak").
//! Drives the real `Snow::set_pointer` -> `Cat::step` -> `Stage::draw` path in working mode.
use super::*;
use effects_core::cat::IdleSample;
use std::fmt::Write as _;
use std::path::PathBuf;

const ATTN_SCALE: usize = 4;
const STAGE_PT_W: usize = 520;
const STAGE_PT_H: usize = 180;
const STAGE_W: usize = STAGE_PT_W * ATTN_SCALE;
const STAGE_H: usize = STAGE_PT_H * ATTN_SCALE;
const STAGE_BYTES: usize = STAGE_W * STAGE_H * 4;

const CROP_W: usize = 480;
const CROP_H: usize = 240;
const CROP_Y0: usize = STAGE_H - CROP_H;

const SECONDS: usize = 19;
const FRAMES: usize = SECONDS * FPS;

const WORKING_IDLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 0,
    stale: false,
});

// Offsets from the live 3D head center in screen points.
const RIGHT_OFFSET: [f64; 2] = [55.0, -3.0];
const LEFT_OFFSET: [f64; 2] = [-53.0, -3.0];
const BLINK_OFFSET: [f64; 2] = [0.0, -22.0];

// Keyframe times (seconds) for the 19.0s choreography.
const T_PASS_START: f64 = 1.40;
const T_PASS_END: f64 = 2.00;
const T_RIGHT_APPROACH_START: f64 = 2.50;
const T_RIGHT_HOLD_START: f64 = 3.40;
const T_RIGHT_HOLD_END: f64 = 5.90;
const T_RIGHT_EXIT_END: f64 = 6.90;
const T_AWAY_TOP_RIGHT: f64 = 7.35;
const T_AWAY_TOP_LEFT: f64 = 8.35;
const T_LEFT_APPROACH_START: f64 = 8.80;
const T_LEFT_HOLD_START: f64 = 9.70;
const T_LEFT_HOLD_END: f64 = 12.20;
const T_LEFT_EXIT_END: f64 = 13.20;
const T_AWAY_HIGH_END: f64 = 14.90;
const T_BLINK_HOLD_START: f64 = 15.90;
const T_BLINK_HOLD_END: f64 = 18.20;
const T_EXIT_END: f64 = 18.80;

#[derive(Clone, Copy, Debug)]
struct BeatLog {
    beat: Beat,
    start_ms: u64,
    end_ms: u64,
    glance: f32,
    phase: &'static str,
    pointer: Option<[f64; 2]>,
}

fn smoothstep(u: f64) -> f64 {
    let t = u.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp_pt(a: [f64; 2], b: [f64; 2], u: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]
}

fn offset_pt(head: [f64; 2], [dx, dy]: [f64; 2]) -> [f64; 2] {
    [head[0] + dx, head[1] + dy]
}

/// Keep every `CatTiming::desktop()` animation duration, state mask, and gap intact,
/// pushing only random idle-beat intervals beyond this 19 s film so stray blinks
/// or ear twitches do not collide with the pointer-driven reactions.
fn film_timing() -> CatTiming {
    let mut timing = CatTiming::desktop();
    const QUIET_RANDOM: [u64; 2] = [600_000, 600_000];
    for beat in [
        Beat::Blink,
        Beat::SlowBlink,
        Beat::EarTwitch,
        Beat::TailSwish,
        Beat::HeadGlance,
        Beat::SitSigh,
    ] {
        let entry = &mut timing.beats[beat as usize];
        entry.interval = QUIET_RANDOM;
        if entry.working.is_some() {
            entry.working = Some(QUIET_RANDOM);
        }
    }
    timing
}

fn pointer_at(t: f64, head: [f64; 2]) -> (Option<[f64; 2]>, &'static str) {
    let pass_left = offset_pt(head, [-110.0, -20.0]);
    let pass_right = offset_pt(head, [110.0, -20.0]);
    let right_enter = offset_pt(head, [110.0, -16.0]);
    let right_stop = offset_pt(head, RIGHT_OFFSET);
    let far_right = offset_pt(head, [160.0, -24.0]);
    let top_right = [head[0] + 150.0, 8.0];
    let top_left = [head[0] - 145.0, 8.0];
    let left_enter = offset_pt(head, [-110.0, -16.0]);
    let left_stop = offset_pt(head, LEFT_OFFSET);
    let far_left = [head[0] - 145.0, (head[1] - 64.0).max(12.0)];
    let away_high = [head[0] - 48.0, 10.0];
    let blink_enter = offset_pt(head, [-16.0, -68.0]);
    let blink_stop = offset_pt(head, BLINK_OFFSET);
    let farewell = offset_pt(head, [26.0, -76.0]);

    if t < T_PASS_START {
        (None, "outside_open")
    } else if t < T_PASS_END {
        let u = (t - T_PASS_START) / (T_PASS_END - T_PASS_START);
        (Some(lerp_pt(pass_left, pass_right, u)), "fast_pass")
    } else if t < T_RIGHT_APPROACH_START {
        let u = smoothstep((t - T_PASS_END) / (T_RIGHT_APPROACH_START - T_PASS_END));
        (
            Some(lerp_pt(pass_right, right_enter, u)),
            "fast_pass_settle",
        )
    } else if t < T_RIGHT_HOLD_START {
        let u = smoothstep(
            (t - T_RIGHT_APPROACH_START) / (T_RIGHT_HOLD_START - T_RIGHT_APPROACH_START),
        );
        (Some(lerp_pt(right_enter, right_stop, u)), "right_approach")
    } else if t < T_RIGHT_HOLD_END {
        (Some(right_stop), "right_hold")
    } else if t < T_RIGHT_EXIT_END {
        let u = smoothstep((t - T_RIGHT_HOLD_END) / (T_RIGHT_EXIT_END - T_RIGHT_HOLD_END));
        (Some(lerp_pt(right_stop, far_right, u)), "right_exit")
    } else if t < T_AWAY_TOP_RIGHT {
        let u = smoothstep((t - T_RIGHT_EXIT_END) / (T_AWAY_TOP_RIGHT - T_RIGHT_EXIT_END));
        (Some(lerp_pt(far_right, top_right, u)), "away_right_to_left")
    } else if t < T_AWAY_TOP_LEFT {
        let u = smoothstep((t - T_AWAY_TOP_RIGHT) / (T_AWAY_TOP_LEFT - T_AWAY_TOP_RIGHT));
        (Some(lerp_pt(top_right, top_left, u)), "away_right_to_left")
    } else if t < T_LEFT_APPROACH_START {
        let u = smoothstep((t - T_AWAY_TOP_LEFT) / (T_LEFT_APPROACH_START - T_AWAY_TOP_LEFT));
        (Some(lerp_pt(top_left, left_enter, u)), "away_right_to_left")
    } else if t < T_LEFT_HOLD_START {
        let u =
            smoothstep((t - T_LEFT_APPROACH_START) / (T_LEFT_HOLD_START - T_LEFT_APPROACH_START));
        (Some(lerp_pt(left_enter, left_stop, u)), "left_approach")
    } else if t < T_LEFT_HOLD_END {
        (Some(left_stop), "left_hold")
    } else if t < T_LEFT_EXIT_END {
        let u = smoothstep((t - T_LEFT_HOLD_END) / (T_LEFT_EXIT_END - T_LEFT_HOLD_END));
        (Some(lerp_pt(left_stop, far_left, u)), "left_exit")
    } else if t < T_AWAY_HIGH_END {
        let mid = 0.5 * (T_LEFT_EXIT_END + T_AWAY_HIGH_END);
        let pos = if t < mid {
            lerp_pt(
                far_left,
                away_high,
                smoothstep((t - T_LEFT_EXIT_END) / (mid - T_LEFT_EXIT_END)),
            )
        } else {
            lerp_pt(
                away_high,
                blink_enter,
                smoothstep((t - mid) / (T_AWAY_HIGH_END - mid)),
            )
        };
        (Some(pos), "away_left_to_top")
    } else if t < T_BLINK_HOLD_START {
        let u = smoothstep((t - T_AWAY_HIGH_END) / (T_BLINK_HOLD_START - T_AWAY_HIGH_END));
        (Some(lerp_pt(blink_enter, blink_stop, u)), "blink_approach")
    } else if t < T_BLINK_HOLD_END {
        (Some(blink_stop), "blink_hold")
    } else if t < T_EXIT_END {
        let u = smoothstep((t - T_BLINK_HOLD_END) / (T_EXIT_END - T_BLINK_HOLD_END));
        (Some(lerp_pt(blink_stop, farewell, u)), "farewell_exit")
    } else {
        (None, "outside_close")
    }
}

fn extract_and_verify_crop(
    pixels: &[u8],
    crop_x0: usize,
    zero_top: &[u8],
    zero_left: &[u8],
    zero_right: &[u8],
    crop: &mut Vec<u8>,
    n: usize,
) {
    let top_bytes = CROP_Y0 * STAGE_W * 4;
    assert!(
        pixels[..top_bytes] == *zero_top,
        "merak frame {n}: non-zero pixel above crop"
    );
    crop.clear();
    let left_bytes = crop_x0 * 4;
    let row_bytes = CROP_W * 4;
    let right_start = (crop_x0 + CROP_W) * 4;
    for y in CROP_Y0..CROP_Y0 + CROP_H {
        let row = &pixels[y * STAGE_W * 4..(y + 1) * STAGE_W * 4];
        assert!(
            row[..left_bytes] == *zero_left,
            "merak frame {n}: non-zero pixel left of crop at y={y}"
        );
        assert!(
            row[right_start..] == *zero_right,
            "merak frame {n}: non-zero pixel right of crop at y={y}"
        );
        crop.extend_from_slice(&row[left_bytes..left_bytes + row_bytes]);
    }
    let (edges, over) = effects_render::premultiplied_check(crop);
    assert!(
        edges > 100 && over == 0,
        "merak frame {n}: premultiplied check failed (edges={edges}, over={over})"
    );
}

fn format_offset(pointer: Option<[f64; 2]>, head: [f64; 2]) -> String {
    match pointer {
        Some([px, py]) => format!(
            "ptr=({px:.2},{py:.2}) rel=({:+.2},{:+.2})",
            px - head[0],
            py - head[1]
        ),
        None => "ptr=none".to_owned(),
    }
}

#[test]
#[ignore = "manual Metal capture of ginger cat pointer attention (Merak), requires MISTLE_ATTENTION_DIR"]
fn merak_pointer_attention_film() {
    let captures_dir = source();
    assert!(
        captures_dir.is_dir(),
        "missing 3D cat captures directory: {}",
        captures_dir.display()
    );

    let out_dir = std::env::var_os("MISTLE_ATTENTION_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .expect("set MISTLE_ATTENTION_DIR to an empty output directory");
    std::fs::create_dir_all(&out_dir).unwrap();
    assert!(
        out_dir.read_dir().unwrap().next().is_none(),
        "use an empty directory for MISTLE_ATTENTION_DIR"
    );

    let mut stage = Stage::new([STAGE_PT_W, STAGE_PT_H], ATTN_SCALE, FPS, None);
    resident(&stage, CatCoat::Ginger, film_timing());

    let bgra_path = out_dir.join("ginger.bgra");
    let mut out = BufWriter::new(std::fs::File::create_new(&bgra_path).unwrap());
    let mut pointer_tsv = String::from("frame\tvisible\tx_pt\ty_pt\tphase\n");
    let mut timeline = String::new();

    let mut anchor = [0.0f64; 2];
    let mut head = [0.0f64; 2];
    let mut crop_x0 = 0usize;
    let mut zero_top = Vec::new();
    let mut zero_left = Vec::new();
    let mut zero_right = Vec::new();
    let mut crop = Vec::with_capacity(CROP_W * CROP_H * 4);

    let mut prev_phase: Option<&'static str> = None;
    let mut active_beat: Option<BeatLog> = None;
    let mut beats: Vec<BeatLog> = Vec::new();

    for n in 0..FRAMES {
        let t = n as f64 / FPS as f64;
        let now_ms = (n * 1000 / FPS) as u64;

        let (pointer, phase) = if n == 0 {
            (None, "outside_open")
        } else {
            pointer_at(t, head)
        };

        if let Some([px, py]) = pointer {
            assert!(
                (0.0..=STAGE_PT_W as f64).contains(&px) && (0.0..=STAGE_PT_H as f64).contains(&py),
                "frame {n}: pointer ({px:.2}, {py:.2}) outside stage [0..{STAGE_PT_W}, 0..{STAGE_PT_H}]"
            );
            stage.snow.set_pointer(t, [px, py]);
            writeln!(pointer_tsv, "{n}\t1\t{px:.4}\t{py:.4}\t{phase}").unwrap();
        } else {
            stage.snow.hide_pointer();
            writeln!(pointer_tsv, "{n}\t0\t0.0000\t0.0000\t{phase}").unwrap();
        }

        let (state, frame_stage, facing, beat, glance) = stage.scene.with_cat(|resident| {
            let cat = resident.unwrap();
            let frame = cat.step(&stage.snow, WORKING_IDLE, &stage.visit, &Plow::default());
            let sample = (
                frame.state,
                frame.stage,
                frame.facing,
                frame.beat,
                frame.glance,
            );
            assert!(
                cat.drawing.preview_frame().is_some(),
                "frame {n}: unexpected vector fallback during 3D Merak capture"
            );
            if n == 0 {
                let target = cat
                    .hit_target(&stage.snow, &[], &stage.visit, &Plow::default(), None)
                    .expect("frame 0: missing seated cat hit target");
                anchor = target.anchor;
                head = target.parts()[0].center;
            }
            sample
        });

        assert_eq!(
            (state, frame_stage, facing),
            (State::Sit, Phase::Hold, Facing::Right),
            "frame {n} ({t:.2}s): expected calm seated Facing::Right in working mode"
        );

        if n == 0 {
            let anchor_px = (anchor[0] * ATTN_SCALE as f64).round() as usize;
            crop_x0 = anchor_px
                .checked_sub(CROP_W / 2)
                .expect("cat anchor too close to left stage edge for crop");
            assert!(
                crop_x0 + CROP_W <= STAGE_W,
                "crop exceeds right stage edge: crop_x0={crop_x0}, CROP_W={CROP_W}, STAGE_W={STAGE_W}"
            );
            zero_top = vec![0u8; CROP_Y0 * STAGE_W * 4];
            zero_left = vec![0u8; crop_x0 * 4];
            zero_right = vec![0u8; (STAGE_W - crop_x0 - CROP_W) * 4];

            writeln!(
                timeline,
                "Mistle Merak pointer-attention capture: {FRAMES} frames ({SECONDS}.0s @ {FPS}fps), crop {CROP_W}x{CROP_H} (Metal {STAGE_W}x{STAGE_H} @{ATTN_SCALE}x)"
            )
            .unwrap();
            writeln!(timeline, "captures: {}", captures_dir.display()).unwrap();
            writeln!(
                timeline,
                "mode: CatTiming::desktop() (random idle intervals extended), idle=Some(IdleSample{{idle_ms:0,stale:false}})"
            )
            .unwrap();
            writeln!(
                timeline,
                "anchor=({:.2},{:.2}) head_center=({:.2},{:.2}) head_rel=({:+.2},{:+.2}) crop_x0={crop_x0}",
                anchor[0],
                anchor[1],
                head[0],
                head[1],
                head[0] - anchor[0],
                head[1] - anchor[1],
            )
            .unwrap();
            writeln!(
                timeline,
                "stops: right=({:+.1},{:+.1}) left=({:+.1},{:+.1}) blink=({:+.1},{:+.1})",
                RIGHT_OFFSET[0],
                RIGHT_OFFSET[1],
                LEFT_OFFSET[0],
                LEFT_OFFSET[1],
                BLINK_OFFSET[0],
                BLINK_OFFSET[1],
            )
            .unwrap();
        }

        if prev_phase != Some(phase) {
            writeln!(
                timeline,
                "  {:5.2}s [PHASE] {:<18} {}",
                t,
                phase,
                format_offset(pointer, head)
            )
            .unwrap();
            prev_phase = Some(phase);
        }

        let cur_beat = beat.map(|(b, _)| b);
        let prev_beat = active_beat.map(|b| b.beat);
        if cur_beat != prev_beat {
            if let Some(mut finished) = active_beat.take() {
                finished.end_ms = now_ms;
                writeln!(
                    timeline,
                    "  {:5.2}s [END]   {:?} ({:.2}s..{:.2}s, {:.2}s, glance={:+.3})",
                    t,
                    finished.beat,
                    finished.start_ms as f64 / 1000.0,
                    finished.end_ms as f64 / 1000.0,
                    (finished.end_ms - finished.start_ms) as f64 / 1000.0,
                    finished.glance
                )
                .unwrap();
                beats.push(finished);
            }
            if let Some(b) = cur_beat {
                let entry = BeatLog {
                    beat: b,
                    start_ms: now_ms,
                    end_ms: now_ms,
                    glance,
                    phase,
                    pointer,
                };
                writeln!(
                    timeline,
                    "  {:5.2}s [BEAT]  {:?} glance={:+.3} phase={} {}",
                    t,
                    b,
                    glance,
                    phase,
                    format_offset(pointer, head)
                )
                .unwrap();
                active_beat = Some(entry);
            }
        }

        stage.draw(&[]);
        let (w, pixels) = stage.target.front_pixels();
        assert_eq!((w, pixels.len()), (STAGE_W, STAGE_BYTES));
        extract_and_verify_crop(
            &pixels,
            crop_x0,
            &zero_top,
            &zero_left,
            &zero_right,
            &mut crop,
            n,
        );
        out.write_all(&crop).unwrap();
    }

    if let Some(mut finished) = active_beat.take() {
        finished.end_ms = (FRAMES * 1000 / FPS) as u64;
        writeln!(
            timeline,
            "  {:5.2}s [END]   {:?} (open at end, {:.2}s..{:.2}s, glance={:+.3})",
            finished.end_ms as f64 / 1000.0,
            finished.beat,
            finished.start_ms as f64 / 1000.0,
            finished.end_ms as f64 / 1000.0,
            finished.glance
        )
        .unwrap();
        beats.push(finished);
    }

    writeln!(timeline, "summary: total_beats={}", beats.len()).unwrap();
    for (i, b) in beats.iter().enumerate() {
        writeln!(
            timeline,
            "  #{}: {:?} start={:.2}s end={:.2}s dur={:.2}s glance={:+.3} phase={} {}",
            i + 1,
            b.beat,
            b.start_ms as f64 / 1000.0,
            b.end_ms as f64 / 1000.0,
            (b.end_ms - b.start_ms) as f64 / 1000.0,
            b.glance,
            b.phase,
            format_offset(b.pointer, head)
        )
        .unwrap();
    }

    // Persist artifacts before behavioral assertions so diagnostics remain inspectable on failure.
    out.flush().unwrap();
    std::fs::write(out_dir.join("pointer.tsv"), &pointer_tsv).unwrap();
    std::fs::write(out_dir.join("timeline.txt"), &timeline).unwrap();
    std::fs::write(
        out_dir.join("meta.env"),
        format!(
            "FRAMES={FRAMES}\nFPS={FPS}\nSECONDS={SECONDS}\nCROP_W={CROP_W}\nCROP_H={CROP_H}\nCROP_X0={crop_x0}\nSCALE={ATTN_SCALE}\nSTAGE_PT_W={STAGE_PT_W}\nSTAGE_PT_H={STAGE_PT_H}\nANCHOR_X={:.4}\nANCHOR_Y={:.4}\nHEAD_X={:.4}\nHEAD_Y={:.4}\n",
            anchor[0], anchor[1], head[0], head[1]
        ),
    )
    .unwrap();
    print!("{timeline}");

    // Strict verification of pointer-attention choreography via Cat::step's returned Beat + glance.
    let quiet_early: Vec<_> = beats
        .iter()
        .filter(|b| b.start_ms < (T_RIGHT_HOLD_START * 1000.0) as u64)
        .collect();
    assert!(
        quiet_early.is_empty(),
        "expected no reactions during outside opening or fast pass-through, got: {quiet_early:?}"
    );

    let right_beats: Vec<_> = beats
        .iter()
        .filter(|b| {
            let s = b.start_ms as f64 / 1000.0;
            (T_RIGHT_HOLD_START..T_RIGHT_HOLD_END).contains(&s)
        })
        .collect();
    assert_eq!(
        right_beats.len(),
        1,
        "expected exactly one right-side reaction (no repeat while held), got: {right_beats:?}"
    );
    let right = right_beats[0];
    assert_eq!(
        right.beat,
        Beat::HeadGlance,
        "right stop must trigger HeadGlance: {right:?}"
    );
    assert!(
        right.glance > 0.0,
        "right stop HeadGlance must have positive glance, got {right:?}"
    );
    assert!(
        right.end_ms - right.start_ms >= 1100,
        "right HeadGlance was cut short: {right:?}"
    );

    let left_beats: Vec<_> = beats
        .iter()
        .filter(|b| {
            let s = b.start_ms as f64 / 1000.0;
            (T_LEFT_HOLD_START..T_LEFT_HOLD_END).contains(&s)
        })
        .collect();
    assert_eq!(
        left_beats.len(),
        1,
        "expected exactly one left-side reaction (no repeat while held), got: {left_beats:?}"
    );
    let left = left_beats[0];
    assert_eq!(
        left.beat,
        Beat::HeadGlance,
        "left stop must trigger HeadGlance: {left:?}"
    );
    assert!(
        left.glance < 0.0,
        "left stop HeadGlance must have negative glance, got {left:?}"
    );
    assert!(
        left.start_ms.saturating_sub(right.start_ms) > 4000,
        "left glance too soon after right glance: right={right:?}, left={left:?}"
    );
    assert!(
        left.end_ms - left.start_ms >= 1100,
        "left HeadGlance was cut short: {left:?}"
    );

    let blink_beats: Vec<_> = beats
        .iter()
        .filter(|b| {
            let s = b.start_ms as f64 / 1000.0;
            (T_BLINK_HOLD_START..T_BLINK_HOLD_END).contains(&s)
        })
        .collect();
    assert_eq!(
        blink_beats.len(),
        1,
        "expected exactly one top-center SlowBlink (no repeat while held), got: {blink_beats:?}"
    );
    let blink = blink_beats[0];
    assert_eq!(
        blink.beat,
        Beat::SlowBlink,
        "top-center stop must trigger SlowBlink: {blink:?}"
    );
    assert!(
        blink.start_ms.saturating_sub(left.start_ms) > 4000,
        "SlowBlink too soon after left glance: left={left:?}, blink={blink:?}"
    );
    assert!(
        blink.end_ms - blink.start_ms >= 950,
        "SlowBlink was cut short: {blink:?}"
    );

    assert_eq!(
        beats.len(),
        3,
        "expected only the 3 choreographed attention reactions (no stray beats), got: {beats:?}"
    );
}
