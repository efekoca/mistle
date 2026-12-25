//! Opt-in offscreen native Metal integration proof for Mistle's 3D cat (`tools/cat-rig`).
//!
//! Feeds pre-rendered top-down premultiplied sRGB RGBA8 frames (`576 × 160`, local origin
//! `(288, 144)` px) as a `288 × 80` pt quad anchored at `(288, 324)` pt through the live
//! Metal `cat_vs`/`cat_fs` pipeline inside `Stage([576, 324], scale=2, fps=60)` so GPU
//! `cat_lift`, snow-bed paw occlusion, falling flakes, and window masking all run on the GPU.

use super::*;
use std::io::{BufReader, Read};
use std::path::Path;

const STAGE_SIZE: [usize; 2] = [576, 324];
const STAGE_SCALE: usize = 2;
const STAGE_FPS: usize = 60;
const OUT_WIDTH: usize = STAGE_SIZE[0] * STAGE_SCALE;
const OUT_HEIGHT: usize = STAGE_SIZE[1] * STAGE_SCALE;
const OUT_BYTES: usize = OUT_WIDTH * OUT_HEIGHT * 4;

const FRAME_W: usize = 576;
const FRAME_H: usize = 160;
const FRAME_BYTES: usize = FRAME_W * FRAME_H * 4;
const QUAD_SIZE_PT: [f32; 2] = [288.0, 80.0];
const ORIGIN_PX: [f32; 2] = [288.0, 144.0];
type Support = [[f32; 4]; 2];
const ORIGIN_SUPPORT: Support = [[0.; 4], [1., 0., 0., 0.]];
const ANCHOR_PT: [f32; 2] = [288.0, 324.0];

/// Matches the initial snow pile seeded in `video::record`.
fn video_seed(stage: &Stage) -> [(Buffer, usize, usize); 1] {
    [stage.pile(std::array::from_fn(|i| {
        let x = i as f32;
        ((4. + 0.45 * (x * 0.21).cos() + 0.5 * (x * 0.07).sin()) * 256.) as u32
    }))]
}

/// Converts one top-down premultiplied sRGB RGBA8 frame into premultiplied Display P3 BGRA8
/// matching `overlay::FORMAT` (`BGRA8Unorm`) and `Stage`'s Display P3 `IOSurface` target.
fn srgb_rgba_to_p3_bgra(rgba: &[u8], width: usize, height: usize, out: &mut [u8]) {
    use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGBitmapInfo, CGBlendMode, CGColorRenderingIntent, CGColorSpace,
        CGContext, CGDataProvider, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
        CGInterpolationQuality, kCGColorSpaceDisplayP3, kCGColorSpaceSRGB,
    };

    assert_eq!(rgba.len(), width * height * 4);
    assert_eq!(out.len(), width * height * 4);

    let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
    let p3 = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).unwrap();
    let data = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(rgba))).unwrap();
    let src_fmt = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    let image = unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            width * 4,
            Some(&srgb),
            CGBitmapInfo(src_fmt),
            Some(&data),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
    .unwrap();
    let dst_fmt = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    let ctx = unsafe {
        CGBitmapContextCreate(
            out.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            Some(&p3),
            dst_fmt,
        )
    }
    .unwrap();
    CGContext::set_blend_mode(Some(&ctx), CGBlendMode::Copy);
    CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::None);
    let rect = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(width as f64, height as f64),
    );
    CGContext::draw_image(Some(&ctx), rect, Some(&image));
}

fn record_raw(rgba_path: &Path, bgra_path: &Path, support: Option<&[Support]>) -> usize {
    let input = std::fs::File::open(rgba_path).expect("open MISTLE_3D_RGBA");
    let len = input.metadata().expect("stat MISTLE_3D_RGBA").len();
    assert!(
        len > 0 && len % FRAME_BYTES as u64 == 0,
        "MISTLE_3D_RGBA size {len} must be a positive multiple of {FRAME_BYTES} ({FRAME_W}x{FRAME_H} RGBA8)"
    );
    let count = (len / FRAME_BYTES as u64) as usize;
    if let Some(points) = support {
        assert_eq!(points.len(), count, "expected four contacts per frame");
        for [xs, weights] in points {
            assert!(xs.iter().all(|x| x.abs() <= QUAD_SIZE_PT[0] * 0.5));
            assert!(weights.iter().all(|&w| w >= 0.));
            assert!((weights.iter().sum::<f32>() - 1.).abs() < 1e-5);
        }
    }
    let mut reader = BufReader::new(input);
    let mut out =
        BufWriter::new(std::fs::File::create_new(bgra_path).expect("create MISTLE_3D_BGRA"));

    let mut stage = Stage::new(STAGE_SIZE, STAGE_SCALE, STAGE_FPS, None);
    stage.snow.set_wind(WINDS[0].1);
    stage.snow.set_power_scale(0.6);
    let seed = video_seed(&stage);

    let mut rgba = vec![0u8; FRAME_BYTES];
    let mut bgra = vec![0u8; FRAME_BYTES];
    for i in 0..count {
        reader
            .read_exact(&mut rgba)
            .expect("read MISTLE_3D_RGBA frame");
        srgb_rgba_to_p3_bgra(&rgba, FRAME_W, FRAME_H, &mut bgra);
        stage.scene.set_cat_quad_frame(
            [FRAME_W, FRAME_H],
            &bgra,
            QUAD_SIZE_PT,
            ORIGIN_PX,
            ANCHOR_PT,
            support.map_or(ORIGIN_SUPPORT, |all| all[i]),
        );
        stage.draw(if i == 0 { &seed } else { &[] });
        let (width, pixels) = stage.target.front_pixels();
        assert_eq!((width, pixels.len()), (OUT_WIDTH, OUT_BYTES));
        out.write_all(&pixels).expect("write MISTLE_3D_BGRA frame");
    }
    out.flush().expect("flush MISTLE_3D_BGRA");
    stage.scene.remove_cat_quad();
    count
}

#[test]
#[ignore = "records 3D Metal BGRA frames when asked"]
fn record() {
    let rgba = std::env::var_os("MISTLE_3D_RGBA").filter(|v| !v.is_empty());
    let bgra = std::env::var_os("MISTLE_3D_BGRA").filter(|v| !v.is_empty());
    match (rgba, bgra) {
        (None, None) => {}
        (Some(rgba), Some(bgra)) => {
            let support: Option<Vec<Support>> = std::env::var_os("MISTLE_3D_PAWS").map(|path| {
                let file = std::fs::File::open(path).expect("open MISTLE_3D_PAWS");
                serde_json::from_reader(BufReader::new(file)).expect("read MISTLE_3D_PAWS")
            });
            record_raw(Path::new(&rgba), Path::new(&bgra), support.as_deref());
        }
        _ => panic!("Set both MISTLE_3D_RGBA and MISTLE_3D_BGRA (or neither to skip)"),
    }
}

fn fill_rect(rgba: &mut [u8], x0: usize, y0: usize, x1: usize, y1: usize, px: [u8; 4]) {
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * FRAME_W + x) * 4;
            rgba[i..i + 4].copy_from_slice(&px);
        }
    }
}

fn synthetic_frame(shift_x: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; FRAME_BYTES];
    // Opaque sRGB ginger body (y = 60..124, above paws).
    fill_rect(
        &mut rgba,
        240 + shift_x,
        60,
        336 + shift_x,
        124,
        [247, 128, 53, 255],
    );
    // Translucent premultiplied neutral gray strip on the left edge (a = 128).
    fill_rect(
        &mut rgba,
        232 + shift_x,
        60,
        240 + shift_x,
        124,
        [64, 64, 64, 128],
    );
    // Translucent premultiplied ginger strip on the right edge (a = 128).
    fill_rect(
        &mut rgba,
        336 + shift_x,
        60,
        344 + shift_x,
        124,
        [123, 64, 26, 128],
    );
    // Opaque paws resting directly on local origin y = 144 (y = 124..144).
    fill_rect(
        &mut rgba,
        264 + shift_x,
        124,
        312 + shift_x,
        144,
        [247, 128, 53, 255],
    );
    // Marker below local origin (y = 146..156): stays below y = 324 pt when unlifted.
    fill_rect(
        &mut rgba,
        276 + shift_x,
        146,
        300 + shift_x,
        156,
        [20, 80, 220, 255],
    );
    rgba
}

#[test]
fn quad_preserves_premultiplied_alpha_snow_occlusion_and_window_mask() {
    let rgba = synthetic_frame(0);
    let mut bgra = vec![0u8; FRAME_BYTES];
    srgb_rgba_to_p3_bgra(&rgba, FRAME_W, FRAME_H, &mut bgra);
    assert_eq!(effects_render::premultiplied_check(&bgra).1, 0);

    let mut stage = Stage::new(STAGE_SIZE, STAGE_SCALE, STAGE_FPS, None);
    stage.scene.set_cat_quad_frame(
        [FRAME_W, FRAME_H],
        &bgra,
        QUAD_SIZE_PT,
        ORIGIN_PX,
        ANCHOR_PT,
        ORIGIN_SUPPORT,
    );

    // 1. Bare floor (h = 0): exact top-down origin alignment, premultiplied alpha, Display P3 BGRA.
    stage.draw(&[]);
    let (width, bare) = stage.target.front_pixels();
    assert_eq!((width, bare.len()), (OUT_WIDTH, OUT_BYTES));
    let (edges, over) = effects_render::premultiplied_check(&bare);
    assert!(edges > 500 && over == 0, "edges={edges} over={over}");

    // Quad top-left is at (288 - 144, 324 - 72) pt = (288, 504) px; body starts at frame y = 60 -> row 564.
    let bare_top = stage.top();
    assert_eq!(bare_top, 504 + 60, "expected body top at row 564");

    // Check opaque ginger center: BGRA order (R > G > B), Display P3 R < sRGB 247.
    let px = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * OUT_WIDTH + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };
    let body = px(&bare, 288 + 288, 504 + 92);
    assert_eq!(body[3], 255);
    assert!(
        body[2] > body[1] && body[1] > body[0] && body[2] < 247,
        "unexpected Display P3 ginger BGRA {body:?}"
    );
    // Neutral premultiplied translucent gray (64, 64, 64, 128) survives without double-premultiplication.
    let gray = px(&bare, 288 + 236, 504 + 92);
    assert!(
        gray[3].abs_diff(128) <= 1
            && gray[0].abs_diff(64) <= 1
            && gray[1].abs_diff(64) <= 1
            && gray[2].abs_diff(64) <= 1,
        "unexpected translucent gray BGRA {gray:?}"
    );
    // Bottom-most on-screen row (y = 647) still shows orange paw, not the blue sub-origin marker.
    let paw_bottom = px(&bare, 288 + 288, OUT_HEIGHT - 1);
    assert_eq!(paw_bottom[3], 255);
    assert!(
        paw_bottom[2] > paw_bottom[0],
        "expected paw above origin, got {paw_bottom:?}"
    );

    // 2. Snow bed (h = 16 pt): GPU cat_lift rises by 16 - min(0.3 * 16, 6) = 11.2 pt,
    //    and the snow bed draws over the buried 4.8 pt of the paws.
    let h = 16u32;
    let lifted_top = stage.crown(h);
    let rise = (bare_top - lifted_top) as f32 / STAGE_SCALE as f32;
    let burial = h as f32 - rise;
    let expected_burial = (0.3 * h as f32).min(6.0);
    assert!(
        (burial - expected_burial).abs() <= 1.0,
        "h={h} rise={rise} burial={burial} expected={expected_burial}"
    );
    let both = stage.target.front_pixels().1;
    assert_eq!(effects_render::premultiplied_check(&both).1, 0);

    stage.scene.remove_cat_quad();
    stage.crown(h);
    let bed = stage.target.front_pixels().1;
    let row = (STAGE_SIZE[1] - h as usize + 1) * STAGE_SCALE * OUT_WIDTH * 4;
    let mut covered = 0usize;
    for (a, b) in bed[row..].chunks_exact(4).zip(both[row..].chunks_exact(4)) {
        if a[3] >= 247 {
            assert!(
                a.iter()
                    .zip(b)
                    .all(|(&c, &v)| (c..=c.saturating_add(8)).contains(&v))
            );
            covered += usize::from(b[3] > a[3]);
        }
    }
    assert!(covered > 0, "expected snow bed to cover the lowered paws");
    // Above the snow bed, the lifted body remains unobstructed.
    let lifted_body = px(&both, 288 + 288, lifted_top + 20);
    let sky = px(&bed, 288 + 288, lifted_top + 20);
    assert_eq!(sky[3], 0);
    assert_eq!(lifted_body[3], 255);
    assert!(lifted_body[2] > lifted_body[0] + 80);

    // 3. Behind clips the quad at window edges, but on the floor she is before the Dock.
    stage.scene.set_cat_quad_frame(
        [FRAME_W, FRAME_H],
        &bgra,
        QUAD_SIZE_PT,
        ORIGIN_PX,
        ANCHOR_PT,
        ORIGIN_SUPPORT,
    );
    let clear = [stage.pile([0; COLS])];
    stage.draw_with_windows(
        &clear,
        &[Window {
            id: 1,
            frame: Rect::new(288., 0., 288., 324.),
            seen: 0.,
        }],
    );
    let half = stage.target.front_pixels().1;
    for y in 0..OUT_HEIGHT {
        for x in (OUT_WIDTH / 2)..OUT_WIDTH {
            assert_eq!(px(&half, x, y)[3], 0, "right half leaked at ({x}, {y})");
        }
    }
    assert_eq!(px(&half, OUT_WIDTH / 2 - 16, 504 + 92)[3], 255);

    let windows = [Window {
        id: 1,
        frame: Rect::new(0., 0., 576., 324.),
        seen: 0.,
    }];
    stage.draw_with_windows(&[], &windows);
    assert!(stage.target.front_pixels().1.iter().all(|&b| b == 0));
    stage
        .snow
        .set_desktop(&mut Desk::new(576., 324., &[]), ObjectLayer::Front);
    stage.draw_with_windows(&[], &windows);
    assert!(stage.target.front_pixels().1 == bare);
    stage.snow.set_dock(Some(Rect::new(144., 280., 288., 44.)));
    stage.draw_with_windows(&[], &windows);
    assert!(stage.target.front_pixels().1 == bare);
    stage.scene.remove_cat_quad();
}

#[test]
fn lift_follows_the_loaded_paws_across_a_step_in_the_bed() {
    let mut stage = Stage::new(STAGE_SIZE, STAGE_SCALE, STAGE_FPS, None);
    let mut frame = vec![0u8; FRAME_BYTES];
    srgb_rgba_to_p3_bgra(&synthetic_frame(0), FRAME_W, FRAME_H, &mut frame);
    // A 16 pt drift on the right half. Leave the paws away from the slope.
    let columns = std::array::from_fn(|i| {
        if i * 2 >= STAGE_SIZE[0] / 2 {
            16 * 256
        } else {
            0
        }
    });
    let mut tops = Vec::new();
    for right in [0., 0.5, 1.] {
        let support = [[-18., 18., -12., 12.], [1. - right, right, 0., 0.]];
        stage.scene.set_cat_quad_frame(
            [FRAME_W, FRAME_H],
            &frame,
            QUAD_SIZE_PT,
            ORIGIN_PX,
            ANCHOR_PT,
            support,
        );
        let bed = stage.pile(columns);
        stage.draw(&[bed]);
        tops.push(stage.top());
    }
    for (i, expected) in [0., 5.6, 11.2].into_iter().enumerate() {
        let lift = (tops[0] as f32 - tops[i] as f32) / STAGE_SCALE as f32;
        assert!((lift - expected).abs() <= 0.5, "load {i}, tops {tops:?}");
    }
}

#[test]
fn the_cat_stands_on_the_round_end_of_the_floor_snow() {
    let mut frame = vec![0u8; FRAME_BYTES];
    srgb_rgba_to_p3_bgra(&synthetic_frame(0), FRAME_W, FRAME_H, &mut frame);
    // Its paws are 36 and 6 pt from the Dock, where three fifths of the depth are left.
    let mut stage = Stage::new(STAGE_SIZE, STAGE_SCALE, STAGE_FPS, None);
    stage.snow.set_dock(Some(Rect::new(306., 280., 200., 44.)));
    let mut top = |support: Support, depth: u32| {
        stage.scene.set_cat_quad_frame(
            [FRAME_W, FRAME_H],
            &frame,
            QUAD_SIZE_PT,
            ORIGIN_PX,
            ANCHOR_PT,
            support,
        );
        stage.crown(depth) as f32 / STAGE_SCALE as f32
    };
    let paws = [-18., 12., 0., 0.];
    let bare = top([paws, [1., 0., 0., 0.]], 0);
    for (weights, expected) in [([1., 0., 0., 0.], 11.2), ([0., 1., 0., 0.], 6.72)] {
        let lift = bare - top([paws, weights], 16);
        assert!((lift - expected).abs() <= 0.5, "{weights:?}: {lift}");
    }
}

#[test]
fn record_streams_raw_frames_through_real_stage() {
    struct TempFile(std::path::PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let tag = format!(
        "mistle-3d-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    );
    let in_file = TempFile(std::env::temp_dir().join(format!("{tag}.rgba")));
    let out_file = TempFile(std::env::temp_dir().join(format!("{tag}.bgra")));

    let mut raw = synthetic_frame(0);
    raw.extend_from_slice(&synthetic_frame(8));
    std::fs::write(&in_file.0, &raw).unwrap();

    assert_eq!(
        record_raw(&in_file.0, &out_file.0, Some(&[ORIGIN_SUPPORT; 2])),
        2
    );
    let out = std::fs::read(&out_file.0).unwrap();
    assert_eq!(out.len(), 2 * OUT_BYTES);
    let f0 = &out[..OUT_BYTES];
    let f1 = &out[OUT_BYTES..];
    assert_eq!(effects_render::premultiplied_check(f0).1, 0);
    assert_eq!(effects_render::premultiplied_check(f1).1, 0);
    assert!(f0 != f1);
    assert!(f0.chunks_exact(4).any(|p| p[3] == 255));
}
