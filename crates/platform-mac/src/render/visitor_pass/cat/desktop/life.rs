//! Exercise the four seated life beats on the live Metal renderer across all coats.
use super::*;
use effects_core::cat::Stage as Phase;

mod interruptions;

const WIDTH: usize = 320;
const HEIGHT: usize = 180;
const SCALE: usize = 2;
const FPS: usize = 30;
const OUT_WIDTH: usize = WIDTH * SCALE;
const OUT_HEIGHT: usize = HEIGHT * SCALE;
const OUT_BYTES: usize = OUT_WIDTH * OUT_HEIGHT * 4;
const ANCHOR_X: f64 = 160.;
const ANCHOR_Y: f32 = 180.;
const TAKES: [(Beat, u64, usize); 4] = [
    (Beat::Wash, 7600, 229),
    (Beat::Scratch, 4400, 133),
    (Beat::Preen, 4800, 145),
    (Beat::Watch, 5200, 157),
];
const TOTAL_FRAMES: usize = 664;

fn requested_coat() -> CatCoat {
    match std::env::var("MISTLE_LIFE_COAT").as_deref() {
        Err(std::env::VarError::NotPresent) | Ok("") | Ok("ginger") => CatCoat::Ginger,
        Ok("grey") => CatCoat::Grey,
        Ok("black") => CatCoat::Black,
        Ok("white") => CatCoat::White,
        Ok(other) => {
            panic!("unknown MISTLE_LIFE_COAT {other:?}; expected ginger, grey, black, or white")
        }
        Err(err) => panic!("invalid MISTLE_LIFE_COAT: {err}"),
    }
}

fn seated(local_ms: f64, beat: Option<(Beat, f64)>) -> CatFrame<'static> {
    CatFrame {
        stage: Phase::Hold,
        x: ANCHOR_X,
        local_ms,
        beat,
        ..frame(State::Sit, Facing::Right)
    }
}

fn floor_columns(pixels: &[u8]) -> Vec<usize> {
    pixels[(OUT_HEIGHT - 1) * OUT_WIDTH * 4..]
        .chunks_exact(4)
        .enumerate()
        .filter_map(|(x, p)| (p[3] > 192).then_some(x))
        .collect()
}

fn floor_split(columns: &[usize]) -> usize {
    let pair = columns
        .windows(2)
        .max_by_key(|w| w[1] - w[0])
        .expect("neutral floor contact needs rear and front paws");
    assert!(pair[1] - pair[0] >= 3, "missing paw gap: {columns:?}");
    (pair[0] + pair[1]).div_ceil(2)
}

fn silhouette_and_diff(pixels: &[u8], neutral: &[u8]) -> (usize, u64) {
    let (mut area, mut diff) = (0usize, 0u64);
    for (p, n) in pixels.chunks_exact(4).zip(neutral.chunks_exact(4)) {
        area += usize::from(p[3] > 128);
        if p != n {
            diff += u64::from(p[0].abs_diff(n[0]))
                + u64::from(p[1].abs_diff(n[1]))
                + u64::from(p[2].abs_diff(n[2]))
                + u64::from(p[3].abs_diff(n[3]));
        }
    }
    (area, diff)
}

/// A click reaches the cat wherever it is drawn, and nowhere else but close beside it.
fn assert_body_hit(stage: &Stage, pixels: &[u8], coat: CatCoat, beat: Beat, n: usize) {
    stage.scene.with_cat(|cat| {
        cat.unwrap().set_bed(&[[0; COLS]; 2], (&stage.snow).into());
    });
    let target = stage.cat_target();
    let mut hits = 0;
    for (x, y) in (4..WIDTH - 4)
        .step_by(3)
        .flat_map(|x| (4..HEIGHT - 4).step_by(3).map(move |y| (x, y)))
    {
        let alpha = |x: usize, y: usize| pixels[4 * (OUT_WIDTH * y + x) + 3];
        let near = SCALE * (y - 4)..=SCALE * (y + 4);
        let near = near.flat_map(|y| (SCALE * (x - 4)..=SCALE * (x + 4)).map(move |x| (x, y)));
        let hit = target.hit_rect([x as f64, y as f64]).is_some();
        let drawn = alpha(SCALE * x, SCALE * y) >= 250;
        assert!(hit || !drawn, "{coat:?} {beat:?} {n}: missed ({x}, {y})");
        assert!(
            !hit || near.into_iter().any(|(x, y)| alpha(x, y) > 0),
            "{coat:?} {beat:?} {n}: hit ({x}, {y})"
        );
        hits += usize::from(hit);
    }
    assert!(hits > 80, "{coat:?} {beat:?} {n}: {hits}");
}

fn verify_coat(coat: CatCoat, mut recording: Option<&mut BufWriter<std::fs::File>>) -> usize {
    let mut stage = Stage::new([WIDTH, HEIGHT], SCALE, FPS, None);
    stage
        .snow
        .set_pointer(0., [ANCHOR_X, f64::from(ANCHOR_Y) - 20.]);
    resident(&stage, coat, CatTiming::desktop());

    // Capture the neutral seated reference without writing it to the BGRA stream.
    let neutral_index = stage.scene.with_cat(|cat| {
        let drawing = &mut cat.unwrap().drawing;
        drawing.update(&seated(0., None), ANCHOR_Y);
        drawing.preview_frame().expect("missing capture").0
    });
    stage.draw(&[]);
    let (width, neutral_pixels) = stage.target.front_pixels();
    assert_eq!((width, neutral_pixels.len()), (OUT_WIDTH, OUT_BYTES));
    let (edges, over) = effects_render::premultiplied_check(&neutral_pixels);
    assert!(edges > 100 && over == 0, "{coat:?} neutral");

    let (neutral_area, _) = silhouette_and_diff(&neutral_pixels, &neutral_pixels);
    let neutral_feet = floor_columns(&neutral_pixels);
    let split_x = floor_split(&neutral_feet);
    let neutral_rear = neutral_feet.iter().filter(|&&x| x < split_x).count();
    let neutral_front = neutral_feet.len() - neutral_rear;
    assert!(neutral_area > 2000 && neutral_rear >= 10 && neutral_front >= 14);

    let (mut written, mut hold_ms) = (0usize, 0.);
    let mut ranges: Vec<(usize, usize)> = Vec::new();

    for (beat, duration_ms, frames) in TAKES {
        let mut first = None;
        let (mut prev_area, mut peak_diff) = (None, 0u64);
        let (mut min_rear, mut min_front) = (usize::MAX, usize::MAX);

        for n in 0..frames {
            let ms = duration_ms as f64 * n as f64 / (frames - 1) as f64;
            let f = seated(hold_ms + ms, Some((beat, ms)));
            let index = stage.scene.with_cat(|cat| {
                let drawing = &mut cat.unwrap().drawing;
                drawing.update(&f, ANCHOR_Y);
                drawing.preview_frame().expect("missing capture").0
            });
            assert_ne!(
                index, neutral_index,
                "{coat:?} {beat:?} {n}: fell back to rest"
            );
            assert_eq!(
                index,
                *first.get_or_insert(index) + n,
                "{coat:?} {beat:?} {n}: skipped or repeated capture"
            );

            let endpoint = n == 0 || n + 1 == frames;
            if recording.is_some() || endpoint || n % 5 == 0 {
                stage.draw(&[]);
                let (w, pixels) = stage.target.front_pixels();
                assert_eq!((w, pixels.len()), (OUT_WIDTH, OUT_BYTES));
                let (edges, over) = effects_render::premultiplied_check(&pixels);
                assert!(edges > 100 && over == 0, "{coat:?} {beat:?} {n}");
                if let Some(out) = &mut recording {
                    out.write_all(&pixels).unwrap();
                    written += 1;
                }

                let (area, diff) = silhouette_and_diff(&pixels, &neutral_pixels);
                assert!(
                    (neutral_area / 2..=neutral_area * 2).contains(&area),
                    "{coat:?} {beat:?} {n}: silhouette {area} vs {neutral_area}"
                );
                if let Some(prev) = prev_area.replace(area) {
                    assert!(
                        area.abs_diff(prev) * 3 <= neutral_area,
                        "{coat:?} {beat:?} {n}: sudden silhouette jump {prev} -> {area}"
                    );
                }
                peak_diff = peak_diff.max(diff);

                let feet = floor_columns(&pixels);
                let rear = feet.iter().filter(|&&x| x < split_x).count();
                let front = feet.len() - rear;
                assert!(
                    feet.len() >= 12,
                    "{coat:?} {beat:?} {n}: floor support lost"
                );
                min_rear = min_rear.min(rear);
                min_front = min_front.min(front);
                if beat != Beat::Scratch {
                    assert!(
                        rear * 2 >= neutral_rear,
                        "{coat:?} {beat:?} {n}: rear {rear}"
                    );
                }
                if beat != Beat::Wash {
                    assert!(
                        front * 2 >= neutral_front,
                        "{coat:?} {beat:?} {n}: front {front}"
                    );
                }
                if endpoint {
                    assert!(
                        rear.abs_diff(neutral_rear) <= 2
                            && front.abs_diff(neutral_front) <= 2
                            && diff <= neutral_area as u64 * 2,
                        "{coat:?} {beat:?} {n}: endpoint not neutral (rear={rear}, front={front}, diff={diff})"
                    );
                }
                assert_body_hit(&stage, &pixels, coat, beat, n);
            }
        }

        let first = first.unwrap();
        let last = first + frames - 1;
        assert!(
            ranges.iter().all(|&(a, b)| last < a || first > b),
            "{coat:?} {beat:?}"
        );
        ranges.push((first, last));
        assert!(
            peak_diff >= neutral_area as u64 * 8,
            "{coat:?} {beat:?}: peak_diff={peak_diff}"
        );
        if beat == Beat::Wash {
            assert!(
                min_front + 3 <= neutral_front,
                "{coat:?} {beat:?}: front paw did not lift"
            );
        } else if beat == Beat::Scratch {
            assert!(
                min_rear + 6 <= neutral_rear,
                "{coat:?} {beat:?}: rear paw did not lift"
            );
        }
        hold_ms += duration_ms as f64 + 1000.;
    }
    written
}

#[test]
fn seated_life_beats_animate_and_return_to_neutral_on_metal() {
    let timing = CatTiming::desktop();
    let mut total = 0usize;
    for (beat, duration_ms, frames) in TAKES {
        let entry = timing.beats[beat as usize];
        assert_eq!(entry.states, &[State::Sit], "{beat:?}");
        assert_eq!(entry.duration, [duration_ms, 0], "{beat:?}");
        assert_eq!((duration_ms as usize * FPS) / 1000 + 1, frames, "{beat:?}");
        total += frames;
    }
    assert_eq!(total, TOTAL_FRAMES);
    assert_eq!(total - TAKES.len(), 660); // Omit each repeated neutral endpoint for playback.

    let path = std::env::var_os("MISTLE_LIFE_BGRA").filter(|v| !v.is_empty());
    let _ = testing::require_cat_frames!(path.is_some());
    if let Some(path) = path {
        let coat = requested_coat();
        let mut out = BufWriter::new(std::fs::File::create_new(path).unwrap());
        let written = verify_coat(coat, Some(&mut out));
        out.flush().unwrap();
        assert_eq!(written, TOTAL_FRAMES);
        println!(
            "{coat:?} life BGRA: {OUT_WIDTH}x{OUT_HEIGHT}, {written} frames, {} bytes",
            written * OUT_BYTES
        );
        return;
    }
    for coat in [
        CatCoat::Ginger,
        CatCoat::Grey,
        CatCoat::Black,
        CatCoat::White,
    ] {
        verify_coat(coat, None);
    }
}

mod attention;
mod flow;
