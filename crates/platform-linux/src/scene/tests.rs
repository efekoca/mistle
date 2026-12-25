//! Draws snow without a window and checks its pixels, like the stills on the other systems.

use effects_core::{DENSITIES, Rect, Window};
use effects_render::{Snow, premultiplied_check};

use super::*;

const SIZE: [u32; 2] = [480, 320];
const FPS: f32 = 30.0;

/// `None` skips the test on a machine without Vulkan, unless it has to have it.
fn painter(test: &str) -> Option<Rc<Painter>> {
    match Painter::new() {
        Ok(painter) => {
            println!("{test} draws on {}", painter.gpu.name);
            Some(painter)
        }
        Err(e) if std::env::var_os("MISTLE_REQUIRE_VULKAN").is_none() => {
            println!("SKIP {test}: {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

fn snow() -> Snow {
    Snow::new(SIZE[0] as f32, SIZE[1] as f32, DENSITIES[2].1, FPS)
}

fn window(x: f64, y: f64, seen: f64) -> Window {
    Window {
        id: 7,
        frame: Rect::new(x, y, 200.0, 100.0),
        seen,
    }
}

/// How much of the pixels in `area` is covered, from 0 to 1.
fn cover(pixels: &[u8], area: Rect) -> f64 {
    let width = SIZE[0] as usize;
    let rows = area.y as usize..(area.y + area.height) as usize;
    let alpha = |x: usize, y: usize| f64::from(pixels[(y * width + x) * 4 + 3]);
    let columns = area.x as usize..(area.x + area.width) as usize;
    let sum: f64 = rows
        .flat_map(|y| columns.clone().map(move |x| (x, y)))
        .map(|(x, y)| alpha(x, y))
        .sum();
    sum / 255.0 / (area.width * area.height)
}

/// The two points just above a window's top edge, away from its corners.
fn crest(w: Window) -> Rect {
    let f = w.frame;
    Rect::new(f.x + 40.0, f.y - 2.0, f.width - 80.0, 2.0)
}

/// `metal` is what the Mac draws for the same steps. An empty edge shows about 0.07.
fn close(what: &str, drawn: f64, metal: f64) {
    println!("{what}: {drawn:.3}, Metal {metal:.3}");
    assert!((drawn - metal).abs() < 0.06, "{what}");
}

#[test]
fn snow_piles_up_and_stays_on_a_window_that_moves() {
    let Some(painter) = painter("snow_still") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter, SIZE).unwrap(), snow());
    let mut now = 0.0;
    let mut run = |scene: &mut Scene, frames: u32, x: f64, dx: f64| {
        let mut picture = Vec::new();
        let mut at = window(x, 180.0, now);
        for _ in 0..frames {
            now += 1.0 / f64::from(FPS);
            at = window(at.frame.x + dx, 180.0, now);
            let params = *snow.step(&[at], &[]);
            picture = scene.render(&params, &[]).unwrap().to_vec();
        }
        (picture, at)
    };
    let (pixels, at) = run(&mut scene, 300, 60.0, 0.0);
    write_png(&pixels, "linux_snow.png");
    let (translucent, over) = premultiplied_check(&pixels);
    assert_eq!(over, 0, "colour above alpha: not premultiplied");
    assert!(translucent > 200, "only {translucent} soft pixels");
    close("window", cover(&pixels, crest(at)), 0.259);
    let floor = Rect::new(0.0, 318.0, 480.0, 2.0);
    close("floor", cover(&pixels, floor), 0.698);

    // Slowly enough to throw nothing off.
    let (pixels, at) = run(&mut scene, 60, 60.0, 1.0);
    write_png(&pixels, "linux_snow_moved.png");
    close("window after moving", cover(&pixels, crest(at)), 0.278);
    let left = Rect::new(62.0, 178.0, 50.0, 2.0);
    close("where it was", cover(&pixels, left), 0.076);
}

#[test]
fn a_pile_follows_its_window_to_another_screen() {
    let Some(painter) = painter("snow_transfer") else {
        return;
    };
    let mut ledger = effects_render::piles::Ledger::default();
    let mut screens = [(); 2].map(|()| (Scene::new(&painter, SIZE).unwrap(), snow(), Vec::new()));
    let at = window(100.0, 180.0, 0.0);
    // Ten seconds on the first screen, then one frame on the second.
    for frame in 1..=301 {
        let now = f64::from(frame) / f64::from(FPS);
        for (i, (scene, snow, picture)) in screens.iter_mut().enumerate() {
            let here = (frame == 301) == (i == 1);
            let windows = [Window { seen: now, ..at }];
            let windows = if here { &windows[..] } else { &[] };
            let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
            let incoming = ledger.before(i, snow, &ids);
            let params = *snow.step(windows, if here { &[] } else { &[7] });
            let copies = effects_render::piles::Ledger::copies(&incoming, snow);
            assert_eq!(copies.len(), usize::from(frame == 301 && i == 1));
            *picture = scene.render(&params, &copies).unwrap().to_vec();
            ledger.after(i, snow, scene.piles(), now);
        }
    }
    write_png(&screens[1].2, "linux_snow_transfer.png");
    // As high as the first test's after the same time, give or take where the flakes fell.
    close("brought", cover(&screens[1].2, crest(at)), 0.259);
}

#[test]
fn a_finer_screen_shows_the_same_snow_in_more_pixels() {
    let Some(painter) = painter("snow_fine") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter, SIZE).unwrap(), snow());
    let share = |pixels: &[u8]| {
        let sum: u64 = pixels.chunks_exact(4).map(|px| u64::from(px[3])).sum();
        sum as f64 / 255.0 / (pixels.len() / 4) as f64
    };
    for _ in 0..30 {
        scene.render(snow.step(&[], &[]), &[]).unwrap();
    }
    let coarse = share(scene.render(snow.step(&[], &[]), &[]).unwrap());
    scene.resize([720, 480]).unwrap();
    let fine = scene.render(snow.step(&[], &[]), &[]).unwrap();
    assert_eq!(fine.len(), 720 * 480 * 4);
    let fine = share(fine);
    println!("covers {coarse:.4}, then {fine:.4}");
    assert!((fine / coarse - 1.0).abs() < 0.1);
}

/// Writes premultiplied B, G, R, A as R, G, B, A to `target/stills`.
fn write_png(bgra: &[u8], name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stills");
    std::fs::create_dir_all(&dir).unwrap();
    let rgba: Vec<u8> = bgra
        .chunks_exact(4)
        .flat_map(|px| [px[2], px[1], px[0], px[3]])
        .collect();
    let file = std::fs::File::create(dir.join(name)).unwrap();
    let mut encoder = png::Encoder::new(file, SIZE[0], SIZE[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgba)
        .unwrap();
}
