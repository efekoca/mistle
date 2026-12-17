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

fn moments(state: State) -> [u64; 5] {
    use State::*;
    match state {
        Sit => [0, 75, 300, 780, 1350],
        SitFront => [0, 110, 160, 280, 360],
        Loaf => [0, 180, 334, 680, 880],
        LieDown => [0, 180, 380, 440, 760],
        Sleep => [0, 700, 1400, 2300, 3200],
        WakeUp => [0, 160, 320, 416, 760],
        Yawn => [0, 580, 920, 1450, 1780],
        SitToStand | StandToSit => [0, 55, 110, 165, 220],
        Stand => [0, 500, 1000, 1500, 2000],
        Stretch => [260, 780, 1150, 1750, 2650],
        Start | Stop => [0, 62, 125, 188, 250],
        Walk => [0, 120, 240, 480, 720],
        Crouch => [0, 224, 420, 700, 980],
        Bat => [0, 130, 230, 310, 480],
        Pounce => [0, 110, 260, 420, 720],
        Hug => [0, 150, 240, 1550, 2340],
        Shake => [0, 180, 290, 400, 620],
        Petted => [0, 110, 290, 380, 555],
        Carried => [0, 79, 80, 220, 340],
        Dangle => [0, 160, 340, 480, 600],
        Land => [0, 61, 80, 140, 300],
        Startled => [0, 40, 140, 340, 920],
        Turn => [0, 127, 150, 210, 320],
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
                let times = if reduced {
                    [0, 185, 220, 305, 440]
                } else {
                    moments(clip.state)
                };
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
            save(&sheet, coat, facing);
        }
    }
}

fn save(pixels: &[u8], coat: CatCoat, facing: Facing) {
    let p3 = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).unwrap();
    let data = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(pixels))).unwrap();
    let format = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    let image = unsafe {
        CGImage::new(
            WIDTH,
            pixels.len() / (WIDTH * 4),
            8,
            32,
            WIDTH * 4,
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
    let direction = if facing == Facing::Left { "left_" } else { "" };
    std::fs::write(
        format!(
            "{dir}/cat_states_{direction}{}.png",
            format!("{coat:?}").to_lowercase()
        ),
        png.to_vec(),
    )
    .unwrap();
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
                let times = if reduced {
                    [173, 174, 199, 200, 219, 220, 274, 275, 351, 352]
                } else {
                    [118, 119, 135, 136, 149, 150, 191, 192, 239, 240]
                };
                let duration = CatTiming::default().clip(State::Turn).duration[reduced as usize];
                for ms in (0..=duration).step_by(16).chain(times) {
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
