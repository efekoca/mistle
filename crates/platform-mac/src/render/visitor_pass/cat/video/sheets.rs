use super::*;
use objc2::AllocAnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_foundation::CFData;
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceDisplayP3,
};
use objc2_foundation::NSDictionary;

const W: usize = 240;
const H: usize = 144;
const WIDTH: usize = W * 10;

fn moments(timing: &CatTiming, state: State, seated: bool, reduced: bool) -> [u64; 5] {
    use State::*;
    let mode = reduced as usize;
    let clip = timing.clip(state).for_posture(seated);
    let end = match state {
        Stand => timing.stand_hold[1],
        Sleep => timing.beats[Beat::SleepSigh as usize].duration[mode],
        _ => clip.duration[mode],
    };
    match state {
        Sit => [
            Beat::SlowBlink,
            Beat::Blink,
            Beat::HeadGlance,
            Beat::TailSwish,
            Beat::SitSigh,
        ]
        .map(|beat| timing.beats[beat as usize].duration[mode] / 2),
        Turn | Land | Bat | Shake => {
            let cue = clip.markers[0].0[mode];
            [0, cue / 2, cue, (cue + end) / 2, end]
        }
        Petted => [
            0,
            end / 2,
            end,
            end + timing.pet_sway / 4,
            end + timing.pet_sway / 2,
        ],
        Walk => [0, end / 8, end / 4, end / 2, 3 * end / 4],
        _ => [0, end / 4, end / 2, 3 * end / 4, end],
    }
}

fn place(sheet: &mut [u8], row: usize, column: usize, pixels: &[u8]) {
    assert!(pixels.chunks_exact(4).any(|p| p[3] == 255));
    for (strip, bg) in [[245, 241, 235], [45, 33, 26]].into_iter().enumerate() {
        for (y, line) in pixels.chunks_exact(W * 4).enumerate() {
            let start = ((row * H + y) * WIDTH + (strip * 5 + column) * W) * 4;
            for (src, dst) in line.chunks_exact(4).zip(sheet[start..].chunks_exact_mut(4)) {
                for i in 0..3 {
                    dst[i] = src[i].saturating_add(((255 - u16::from(src[3])) * bg[i] / 255) as u8);
                }
                dst[3] = 255;
            }
        }
    }
}

#[test]
fn all_states_in_both_directions_at_2x() {
    let timing = CatTiming::default();
    let mut stage = Stage::new([W / 2, H / 2], 2, 60, None);
    for coat in [
        CatCoat::Ginger,
        CatCoat::Grey,
        CatCoat::Black,
        CatCoat::White,
    ] {
        for facing in [Facing::Right, Facing::Left] {
            let turns = [(false, false), (true, false), (false, true), (true, true)];
            let rows = timing
                .clips
                .iter()
                .filter(|c| c.state != State::Turn)
                .map(|clip| (clip, false, false))
                .chain(turns.map(|(seated, reduced)| (timing.clip(State::Turn), seated, reduced)));
            let mut sheet = vec![0; WIDTH * H * (timing.clips.len() - 1 + turns.len()) * 4];
            for (row, (clip, seated, reduced)) in rows.enumerate() {
                let times = moments(&timing, clip.state, seated, reduced);
                for (col, ms) in times.into_iter().enumerate() {
                    let mut f = if clip.state == State::Turn {
                        turn(facing, seated, reduced, ms as f64)
                    } else {
                        frame(clip.state, facing)
                    };
                    f.x = if facing == Facing::Left { 65. } else { 55. };
                    f.local_ms = ms as f64;
                    match f.state {
                        State::Stand => f.stage = Phase::Hold,
                        State::Walk => f.stride = f.local_ms * art::CYCLE / clip.duration[0] as f64,
                        State::Sit => {
                            f.beat = Some((
                                [
                                    Beat::SlowBlink,
                                    Beat::Blink,
                                    Beat::HeadGlance,
                                    Beat::TailSwish,
                                    Beat::SitSigh,
                                ][col],
                                f.local_ms,
                            ))
                        }
                        State::Sleep => f.beat = Some((Beat::SleepSigh, f.local_ms)),
                        State::Petted if ms > clip.duration[0] => {
                            f.stage = Phase::Hold;
                            f.local_ms -= clip.duration[0] as f64;
                        }
                        _ => {}
                    }
                    assert!(art::sample(&f, 0.).is_some());
                    stage.scene.update_cat(
                        coat,
                        || Cat::new(17, &stage.snow, CatTiming::default()),
                        |cat| {
                            cat.drawing = Default::default();
                            cat.drawing.update(&f, 64.);
                        },
                    );
                    stage.draw(&[]);
                    let (width, pixels) = stage.target.front_pixels();
                    assert_eq!((width, pixels.len()), (W, W * H * 4));
                    place(&mut sheet, row, col, &pixels);
                }
            }
            let direction = if facing == Facing::Left { "left_" } else { "" };
            let name = format!("cat_states_{direction}{coat:?}").to_lowercase();
            save(&sheet, WIDTH, &name);
        }
    }
}

fn save(pixels: &[u8], width: usize, name: &str) {
    let p3 = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).unwrap();
    let data = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(pixels))).unwrap();
    let format = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    let image = unsafe {
        CGImage::new(
            width,
            pixels.len() / (width * 4),
            8,
            32,
            width * 4,
            Some(&p3),
            CGBitmapInfo(format),
            Some(&data),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
    .unwrap();
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
    let png = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .unwrap();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/stills");
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(format!("{dir}/{name}.png"), png.to_vec()).unwrap();
}

fn islands(pixels: &[u8]) -> usize {
    let mut mask: Vec<_> = pixels.chunks_exact(4).map(|p| p[3] >= 95).collect();
    let mut stack = Vec::new();
    let mut count = 0;
    for i in 0..mask.len() {
        if !std::mem::take(&mut mask[i]) {
            continue;
        }
        let mut area = 0;
        stack.push(i);
        while let Some(p) = stack.pop() {
            area += 1;
            let (x, y) = (p % W, p / W);
            assert!(x > 0 && x + 1 < W && y > 0 && y + 1 < H, "clipped turn");
            for row in [p - W, p, p + W] {
                for k in [row - 1, row, row + 1] {
                    if std::mem::take(&mut mask[k]) {
                        stack.push(k);
                    }
                }
            }
        }
        // Ignore tiny antialiasing specks outside the silhouette.
        count += usize::from(area >= 5);
    }
    count
}

#[test]
fn turns_keep_one_connected_silhouette_at_2x() {
    let mut stage = Stage::new([W / 2, H / 2], 2, 60, None);
    for from in [Facing::Right, Facing::Left] {
        for seated in [false, true] {
            for reduced in [false, true] {
                let clip = CatTiming::default().clip(State::Turn).for_posture(seated);
                let duration = clip.duration[reduced as usize];
                let mut times: Vec<_> = (0..=duration).step_by(16).collect();
                let mut last = Vec::new();
                for ms in 0..=duration {
                    let pose = art::sample(&turn(from, seated, reduced, ms as f64), 0.).unwrap();
                    if ms > 0 && last.iter().copied().ne(pose.parts().iter().map(|p| p.tile)) {
                        times.extend([ms - 1, ms]);
                    }
                    last.clear();
                    last.extend(pose.parts().iter().map(|p| p.tile));
                }
                let swap = clip.markers[0].0[reduced as usize];
                times.extend([swap - 1, swap, duration]);
                times.sort_unstable();
                times.dedup();
                for ms in times {
                    let mut f = turn(from, seated, reduced, ms as f64);
                    f.x = 60.;
                    stage.scene.update_cat(
                        CatCoat::Ginger,
                        || Cat::new(17, &stage.snow, CatTiming::default()),
                        |cat| cat.drawing.update(&f, 64.),
                    );
                    stage.draw(&[]);
                    assert_eq!(islands(&stage.target.front_pixels().1), 1, "{f:?}");
                }
            }
        }
    }
}

#[test]
fn left_stance_rises_on_the_pile_under_the_far_hind_paw() {
    let mut stage = Stage::new([192, 144], 3, 30, None);
    let mut f = frame(State::Stand, Facing::Left);
    f.x = 96.;
    stage.scene.update_cat(
        CatCoat::Ginger,
        || Cat::new(17, &stage.snow, CatTiming::default()),
        |cat| cat.drawing.update(&f, 144.),
    );
    let bare = stage.crown(0);
    for (side, expected) in [(1., 2.8), (-1., 0.)] {
        let pile = stage.pile(std::array::from_fn(|i| {
            let dx = 2. * i as f64 - f.x;
            if dx * side > 20. { 16 * 256 } else { 0 }
        }));
        stage.draw(&[pile]);
        let rise = (bare as f32 - stage.top() as f32) / 3.;
        assert!((rise - expected).abs() < 0.5, "{rise}");
    }
}

#[test]
fn dusting_grows_opaque_grains_on_every_coat() {
    const COATS: [CatCoat; 4] = [
        CatCoat::Ginger,
        CatCoat::Grey,
        CatCoat::Black,
        CatCoat::White,
    ];
    // Drive deposition independently so no falling flake can affect the pixel test.
    let snow = Snow::new(192., 56., DENSITIES[effects_core::DEFAULT_DENSITY].1, 20.);
    let timing = || CatTiming {
        snow_fill: 800,
        ..CatTiming::default()
    };
    for scale in [1, 2, 3] {
        let mut stage = Stage::new([80, 56], scale, 20, None);
        let (w, h) = (80 * scale, 56 * scale);
        let mut sheet = vec![0; 8 * w * 4 * h * 4];
        let mut bare = [const { Vec::new() }; 4];
        let mut previous = 0;
        for step in 0..=16 {
            let frames = COATS.map(|coat| {
                stage.scene.update_cat(
                    coat,
                    || Cat::new(17, &snow, timing()),
                    |cat| {
                        if coat == CatCoat::Ginger {
                            let f = cat.step(&snow, None, &stage.visit, &Plow::default());
                            assert_eq!(f.state, State::Sit);
                            cat.drawing.uniforms.anchor = [43., 49.];
                        }
                    },
                );
                stage.draw(&[]);
                let pixels = stage.target.front_pixels().1;
                assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
                pixels
            });
            if step == 0 {
                bare = frames;
                continue;
            }
            // Where the bare coats differed, matching final pixels mean the
            // overlying snow hid the fur completely, even on the first grains.
            let mut coverage = 0;
            let mut solid = 0;
            let mut white = 0;
            let mut contrast = [0; 4];
            for i in (0..w * h * 4).step_by(4) {
                let p = &frames[0][i..i + 4];
                // Compositing the same snow attenuates the black/white coat
                // difference by (1 - alpha). Beyond the fur, measure alpha directly.
                let before = bare[2][i + 2].abs_diff(bare[3][i + 2]);
                let after = frames[2][i + 2].abs_diff(frames[3][i + 2]);
                coverage += usize::from(before.saturating_sub(after))
                    + usize::from(p[3].saturating_sub(bare[0][i + 3]));
                if before > 40 && p[3] == 255 && frames.iter().all(|f| &f[i..i + 4] == p) {
                    solid += 1;
                    white += usize::from(p[2] > 240);
                }
                for c in 0..4 {
                    if (i..i + 4).any(|j| frames[c][j].abs_diff(bare[c][j]) > 12) {
                        contrast[c] += 1;
                    }
                }
            }
            assert!(
                coverage > previous,
                "{scale}x step {step}: {coverage} vs {previous}"
            );
            previous = coverage;
            if step % 2 == 0 {
                assert!(
                    solid >= scale * scale && white > 0,
                    "{scale}x step {step}: {solid} solid, {white} bright"
                );
                assert!(
                    contrast.into_iter().all(|n| n > 0),
                    "{scale}x step {step}: {contrast:?}"
                );
                for (row, frame) in frames.iter().enumerate() {
                    for (y, line) in frame.chunks_exact(w * 4).enumerate() {
                        let start = ((row * h + y) * 8 + step / 2 - 1) * w * 4;
                        sheet[start..start + w * 4].copy_from_slice(line);
                    }
                }
            }
        }
        save(&sheet, 8 * w, &format!("cat_dusting_{scale}x"));
    }
}
