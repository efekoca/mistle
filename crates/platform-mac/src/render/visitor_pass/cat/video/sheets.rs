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
        Turn => unreachable!(),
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
fn all_right_facing_states_at_2x() {
    let timing = CatTiming::default();
    let mut stage = Stage::new([W / 2, H / 2], 2, 60, None);
    for coat in [
        CatCoat::Ginger,
        CatCoat::Grey,
        CatCoat::Black,
        CatCoat::White,
    ] {
        let mut sheet = vec![0; WIDTH * H * 24 * 4];
        for (row, clip) in timing
            .clips
            .iter()
            .filter(|c| c.state != State::Turn)
            .enumerate()
        {
            for (col, ms) in moments(clip.state).into_iter().enumerate() {
                let mut f = frame(clip.state);
                f.x = 55.;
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
        save(&sheet, coat);
    }
}

fn save(pixels: &[u8], coat: CatCoat) {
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
    std::fs::write(
        format!(
            "{dir}/cat_states_{}.png",
            format!("{coat:?}").to_lowercase()
        ),
        png.to_vec(),
    )
    .unwrap();
}
