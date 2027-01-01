//! Shorten only the waits between gestures, not the clips or the eyelid clock.
use super::*;
use effects_core::cat::Stage as Phase;

fn sample(coat: CatCoat, ms: u64, timing: &CatTiming) -> CatFrame<'static> {
    use Beat::*;
    use State::*;
    let (posture, cues): (_, &[(u64, Beat)]) = match coat {
        CatCoat::Ginger => (
            Sit,
            &[
                (260, EarTwitch),
                (1060, HeadGlance),
                (2700, SlowBlink),
                (4270, SitSigh),
            ],
        ),
        CatCoat::Grey => (
            SitFront,
            &[
                (770, HeadGlance),
                (2440, TailSwish),
                (5340, EarTwitch),
                (6140, SlowBlink),
            ],
        ),
        CatCoat::White => (
            Loaf,
            &[
                (2220, Blink),
                (2900, EarTwitch),
                (3710, SitSigh),
                (7430, Blink),
            ],
        ),
        CatCoat::Black => (Sleep, &[(3200, DreamTwitch), (4080, SleepSigh)]),
    };
    let entry = if posture == Sleep { LieDown } else { posture };
    let lead = timing.clip(entry).duration[0];
    let exit = 8000 - timing.clip(posture).exit[0];
    let mut f = frame(posture, Facing::Right);
    f.x = 160.;
    f.glance = if posture == Sit { -0.94 } else { 0.88 };
    if ms < lead {
        f.state = entry;
        f.local_ms = ms as f64;
    } else if posture == SitFront && ms >= exit {
        f.stage = Phase::Exit;
        f.local_ms = (ms - exit) as f64;
    } else {
        f.stage = Phase::Hold;
        f.local_ms = (ms - lead) as f64;
        for &(start, beat) in cues {
            if (start..start + timing.beats[beat as usize].duration[0]).contains(&ms) {
                f.beat = Some((beat, (ms - start) as f64));
            }
        }
    }
    f
}

#[test]
fn held_reactions_keep_the_paws_planted_on_metal() {
    let path = std::env::var_os("MISTLE_REACTIONS_BGRA");
    testing::require_cat_frames!(path.is_some());
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let timing = CatTiming::desktop();
    for coat in [
        CatCoat::Ginger,
        CatCoat::Grey,
        CatCoat::White,
        CatCoat::Black,
    ] {
        let mut stage = Stage::new([320, 180], 2, 30, None);
        resident(&stage, coat, CatTiming::default());
        let mut support = None;
        let mut indices = Vec::new();
        for n in 0..240 {
            let f = sample(coat, (n * 1000 + 15) / 30, &timing);
            stage.scene.with_cat(|cat| {
                let drawing = &mut cat.unwrap().drawing;
                drawing.update(&f, 180.);
                indices.push(drawing.preview_frame().unwrap().0);
            });
            if recording.is_some() || n % 10 == 0 {
                stage.draw(&[]);
                let (width, pixels) = stage.target.front_pixels();
                assert_eq!((width, pixels.len()), (640, 640 * 360 * 4));
                let (edges, over) = effects_render::premultiplied_check(&pixels);
                assert!(edges > 100 && over == 0, "{coat:?} {n}");
                if f.stage == Phase::Hold && !matches!(f.beat, Some((Beat::DreamTwitch, _))) {
                    // Only the floor row measures contact. Breathing changes
                    // the sliver of space under the belly just above it.
                    let feet: Vec<_> = pixels[359 * width * 4..]
                        .chunks_exact(4)
                        .enumerate()
                        .filter_map(|(i, p)| (p[3] > 192).then_some(i))
                        .collect();
                    assert!(!feet.is_empty(), "{coat:?} {n}");
                    let first = support.get_or_insert_with(|| feet.clone());
                    // The last column of a paw may just pass the limit, or just not.
                    let apart =
                        |a: &[usize], b: &[usize]| a.iter().filter(|x| !b.contains(x)).count();
                    let differ = apart(first, &feet) + apart(&feet, first);
                    assert!(differ <= 1, "{coat:?} {n}: {first:?} {feet:?}");
                }
                if let Some(out) = &mut recording {
                    out.write_all(&pixels).unwrap();
                }
            }
        }
        if recording.is_some() {
            println!("{coat:?} {indices:?}");
        }
    }
    if let Some(mut out) = recording {
        out.flush().unwrap();
    }
}
