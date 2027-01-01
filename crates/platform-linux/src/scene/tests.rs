//! Draws snow without a window and checks its pixels, like the stills on the other systems.

use effects_core::cat::CatTiming;
use effects_core::objects::{Desk, NEW_RADIUS, Saved};
use effects_core::plow::Plow;
use effects_core::tree::{TreeGift, TreeGifts};
use effects_core::visit::{Greeting, Visit};
use effects_core::visitor::{Motion, Petting, sample};
use effects_core::{DENSITIES, ObjectLayer, Rect, Window};
use effects_render::cat::testing::{captures_path, ginger_or_fixture};
use effects_render::cat::{Cat, Play};
use effects_render::{DOCK, Snow, premultiplied_check};

use super::*;

const SIZE: [u32; 2] = [480, 320];
const FPS: f32 = 30.0;

/// `None` skips the test on a machine without Vulkan, unless it has to have it.
pub fn painter(test: &str) -> Option<Rc<Painter>> {
    match Painter::new(None, None) {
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
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    let mut now = 0.0;
    let mut run = |scene: &mut Scene, frames: u32, x: f64, dx: f64| {
        let mut picture = Vec::new();
        let mut at = window(x, 180.0, now);
        for _ in 0..frames {
            now += 1.0 / f64::from(FPS);
            at = window(at.frame.x + dx, 180.0, now);
            let params = *snow.step(&[at], &[]);
            picture = scene.picture(SIZE, (&params).into()).unwrap().to_vec();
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
    let mut screens = [(); 2].map(|()| (Scene::new(&painter).unwrap(), snow(), Vec::new()));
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
            let frame = Frame {
                copies: &copies,
                ..Frame::from(&params)
            };
            *picture = scene.picture(SIZE, frame).unwrap().to_vec();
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
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    let share = |pixels: &[u8]| {
        let sum: u64 = pixels.chunks_exact(4).map(|px| u64::from(px[3])).sum();
        sum as f64 / 255.0 / (pixels.len() / 4) as f64
    };
    for _ in 0..30 {
        scene.picture(SIZE, snow.step(&[], &[]).into()).unwrap();
    }
    let coarse = share(scene.picture(SIZE, snow.step(&[], &[]).into()).unwrap());
    let fine = scene
        .picture([720, 480], snow.step(&[], &[]).into())
        .unwrap();
    assert_eq!(fine.len(), 720 * 480 * 4);
    let fine = share(fine);
    println!("covers {coarse:.4}, then {fine:.4}");
    assert!((fine / coarse - 1.0).abs() < 0.1);
}

fn write_png(bgra: &[u8], name: &str) {
    write_png_of(SIZE, bgra, name);
}

/// Writes premultiplied B, G, R, A as R, G, B, A to `target/stills`.
pub fn write_png_of(size: [u32; 2], bgra: &[u8], name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stills");
    std::fs::create_dir_all(&dir).unwrap();
    let rgba: Vec<u8> = bgra
        .chunks_exact(4)
        .flat_map(|px| [px[2], px[1], px[0], px[3]])
        .collect();
    let file = std::fs::File::create(dir.join(name)).unwrap();
    let mut encoder = png::Encoder::new(file, size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgba)
        .unwrap();
}

#[test]
fn snow_pushed_along_the_floor_packs_into_a_ball() {
    let Some(painter) = painter("snow_ball") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    let mut desk = Desk::new(f64::from(SIZE[0]), f64::from(SIZE[1]), &[]);
    // Two and a half points everywhere.
    let bed = painter.gpu.buffer(ROW, vk::BufferUsageFlags::TRANSFER_SRC);
    let bed = bed.unwrap();
    painter
        .gpu
        .write(&bed, 0, bytemuck::cast_slice(&[640u32; COLS]));
    let frame = Frame {
        copies: &[(bed.buffer, 0, 0)],
        ..Frame::from(snow.step(&[], &[]))
    };
    scene.picture(SIZE, frame).unwrap();
    let mut picture = Vec::new();
    let mut formed = None;
    for frame in 1..=120 {
        let now = f64::from(frame) / f64::from(FPS);
        match formed {
            // Inside the snow: a pointer above it gathers nothing.
            None => snow.set_pointer(now, [40.0 + 120.0 * now, 319.0]),
            Some(_) => snow.hide_pointer(),
        }
        let scooped = scene.scooped();
        snow.step_objects(&mut desk, ObjectLayer::Behind, &[], now, Some(scooped));
        if desk.count() == 1 && formed.is_none() {
            formed = Some(frame);
        }
        let params = *snow.step(&[], &[]);
        picture = scene.picture(SIZE, (&params).into()).unwrap().to_vec();
    }
    painter.gpu.destroy_buffer(&bed);
    write_png(&picture, "linux_snow_ball.png");
    println!("a ball after {formed:?} frames");
    let ball = desk.balls().next().expect("a ball");
    assert!(ball.r >= NEW_RADIUS);
    let middle = Rect::new(ball.x - 4.0, ball.y - 4.0, 8.0, 8.0);
    assert!(cover(&picture, middle) > 0.98, "the ball is drawn");
}

/// How many pixels are far from grey, which snow is close to.
fn coloured(pixels: &[u8]) -> usize {
    let spread = |px: &&[u8]| px[..3].iter().max().unwrap() - px[..3].iter().min().unwrap() > 60;
    pixels.chunks_exact(4).filter(spread).count()
}

#[test]
fn a_snowman_wears_its_hat_and_breaks_when_dropped() {
    let Some(painter) = painter("snowman") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    let stack = Saved {
        x: 240.0,
        radii: vec![24.0, 17.0],
    };
    let mut desk = Desk::new(f64::from(SIZE[0]), f64::from(SIZE[1]), &[stack]);
    let mut frame = 0;
    let mut run = |desk: &mut Desk, snow: &mut Snow, style, frames: u32| {
        let mut picture = Vec::new();
        for _ in 0..frames {
            frame += 1;
            let now = f64::from(frame) / f64::from(FPS);
            let scooped = scene.scooped();
            snow.step_objects(desk, ObjectLayer::Behind, &[], now, Some(scooped));
            let outfit = outfit(desk.snowman_heads(), style);
            snow.step(&[], &[]);
            let frame = Frame {
                shatter: snow.shatter_frame(),
                outfit,
                ..Frame::from(snow.params())
            };
            picture = scene.picture(SIZE, frame).unwrap().to_vec();
        }
        picture
    };
    let plain = run(&mut desk, &mut snow, SnowmanStyle::Plain, 5);
    let dressed = run(&mut desk, &mut snow, SnowmanStyle::TopHat, 5);
    write_png(&dressed, "linux_snowman.png");
    let (bare, cloth) = (coloured(&plain), coloured(&dressed));
    println!("{bare} coloured pixels, then {cloth}");
    assert!(bare < 20 && cloth > 100);

    let clock = |frame: u32| f64::from(frame) / f64::from(FPS);
    assert!(desk.grab([240.0, 296.0], clock(10)));
    for step in 1..=20 {
        desk.drag([240.0, 296.0 - 12.0 * f64::from(step)], clock(10 + step));
        run(&mut desk, &mut snow, SnowmanStyle::TopHat, 1);
    }
    desk.drag([240.0, 56.0], clock(31));
    run(&mut desk, &mut snow, SnowmanStyle::TopHat, 10);
    desk.release(clock(41));
    let broken = (0..60).find_map(|_| {
        let picture = run(&mut desk, &mut snow, SnowmanStyle::TopHat, 1);
        snow.has_active_shatter().then_some(picture)
    });
    assert!(broken.is_some(), "it broke");
    let pieces = run(&mut desk, &mut snow, SnowmanStyle::TopHat, 4);
    write_png(&pieces, "linux_snowman_broken.png");
    assert_eq!(desk.count(), 0);
    assert!(coloured(&pieces) > 50, "the hat flies off");
    let rest = run(&mut desk, &mut snow, SnowmanStyle::TopHat, 60);
    write_png(&rest, "linux_snowman_heap.png");
    let heap = cover(&rest, Rect::new(225.0, 316.0, 30.0, 4.0));
    println!("the heap covers {heap:.3}");
    assert!(heap > 0.9, "it lies in a heap");
}

#[test]
fn a_tree_stands_on_the_floor_with_its_lights_on() {
    let Some(painter) = painter("tree") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    let tree = effects_core::tree::Tree {
        enabled: true,
        ..Default::default()
    };
    let stand = tree::Stand {
        base: [240.0, 320.0],
        scale: 1.0,
    };
    let sprites = tree::sprites(&tree, &TreeGifts::default(), stand, true, 0.0);
    let params = *snow.step(&[], &[]);
    let mut show = |tree| {
        let frame = Frame {
            tree,
            ..Frame::from(&params)
        };
        scene.picture(SIZE, frame).unwrap().to_vec()
    };
    let bare = show(&[]);
    let picture = show(&sprites);
    write_png(&picture, "linux_tree.png");
    let trunk = Rect::new(234.0, 300.0, 12.0, 18.0);
    assert!(cover(&bare, trunk) < 0.2 && cover(&picture, trunk) > 0.99);
    let beside = Rect::new(120.0, 200.0, 40.0, 100.0);
    assert!((cover(&bare, beside) - cover(&picture, beside)).abs() < 0.05);
    // The needles are green, the balls red and the lights warm.
    let pixels = || {
        picture
            .chunks_exact(4)
            .map(|px| [px[2], px[1], px[0]].map(i32::from))
    };
    let green = pixels().filter(|[r, g, b]| g - r > 20 && g - b > 5).count();
    let red = pixels()
        .filter(|[r, g, b]| r - g > 80 && r - b > 40)
        .count();
    println!("{green} green pixels, {red} red ones");
    assert!(green > 3000 && red > 100);

    // A box of the user's own, clear of the tree.
    let far = TreeGifts::new(true, &[TreeGift { style: 1, x: 142.0 }]);
    let with = show(&tree::sprites(&tree, &far, stand, true, 0.0));
    write_png(&with, "linux_tree_gift.png");
    let gift = Rect::new(303.0, 292.0, 26.0, 26.0);
    println!("the box covers {:.3}", cover(&with, gift));
    assert!(cover(&with, gift) > 0.9 && cover(&bare, gift) < 0.2);
}

#[test]
fn the_plow_comes_out_of_one_fir_clears_the_panel_and_leaves_through_the_other() {
    let Some(painter) = painter("snow_plow") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    let panel = Rect::new(20.0, 260.0, 440.0, 60.0);
    snow.set_dock(Some(panel));
    // Two and a half points, less towards the ends.
    let mut heights = [0u32; COLS];
    for (i, height) in heights[..220].iter_mut().enumerate() {
        *height = 640.min((i + 1).min(220 - i) as u32 * 128);
    }
    let bed = painter.gpu.buffer(ROW, vk::BufferUsageFlags::TRANSFER_SRC);
    let bed = bed.unwrap();
    painter.gpu.write(&bed, 0, bytemuck::cast_slice(&heights));
    // The first step with a panel empties its slot.
    for _ in 0..2 {
        snow.step(&[], &[]);
    }
    let seed = Frame {
        copies: &[(bed.buffer, 0, DOCK)],
        ..Frame::from(snow.params())
    };
    scene.picture(SIZE, seed).unwrap();

    let size = SIZE.map(f64::from);
    let (mut plow, mut stage) = (Plow::with_scale(PLOW_SCALE), None);
    let mut step = |plow: &mut Plow| {
        let pass = plow.step(1.0 / f64::from(FPS), size, Some(panel), false, false);
        stage = snow.transition(stage, pass.and_then(|pass| pass.stage));
        snow.set_plow_frame(pass.as_ref());
        let frame = Frame {
            plow: pass.map(|pass| pass.pose),
            stage,
            ..Frame::from(snow.step(&[], &[]))
        };
        let tip = pass.map(|pass| f64::from(pass.pose.anchor[0]) + 100.0);
        (tip, scene.picture(SIZE, frame).unwrap().to_vec())
    };
    let middle = Rect::new(100.0, 258.0, 60.0, 2.0);
    let (_, before) = step(&mut plow);
    plow.start(size, Some(panel));
    let (mut firs, mut half) = (None, None);
    let after = loop {
        let (tip, picture) = step(&mut plow);
        match tip {
            None => break picture,
            Some(tip) if tip > 20.0 && firs.is_none() => firs = Some(picture),
            Some(tip) if tip > 260.0 && half.is_none() => half = Some((tip, picture)),
            Some(_) => {}
        }
    };
    painter.gpu.destroy_buffer(&bed);
    let (firs, (tip, half)) = (firs.unwrap(), half.unwrap());
    write_png(&firs, "linux_plow_firs.png");
    write_png(&half, "linux_plow.png");
    write_png(&after, "linux_plow_after.png");
    let bare = [&before, &after].map(|picture| coloured(picture));
    let [firs, vehicle] = [&firs, &half].map(|picture| coloured(picture));
    println!("{bare:?} coloured pixels without it, {firs} at the firs, {vehicle} half way");
    assert!(bare[0] < 20 && bare[1] < 20 && firs > 100 && vehicle > 300);
    // Until the plow is gone it has snowed again.
    let lies = [&before, &half].map(|picture| cover(picture, middle));
    println!("the snow covers {lies:.3?}");
    assert!(lies[0] > 0.95 && lies[1] < 0.65);
    let bank = cover(&half, Rect::new(tip, 252.0, 10.0, 6.0));
    println!("the bank before the blade covers {bank:.3}");
    assert!(bank > 0.5);
}

#[test]
fn hesper_comes_through_a_gate_greets_and_leaves() {
    let Some(painter) = painter("hesper") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    let panel = Rect::new(20.0, 240.0, 440.0, 80.0);
    snow.set_dock(Some(panel));
    let size = SIZE.map(f64::from);
    let (mut visit, mut stage) = (Visit::default(), None);
    let mut step = |visit: &mut Visit| {
        let step = visit.step(1.0 / f64::from(FPS), size, Some(panel), false);
        snow.set_visit(step.as_ref());
        stage = snow.transition(stage, visit.stage());
        let frame = Frame {
            visitor: step.map(|step| (step, visit.opacity(&step))),
            stage,
            ..Frame::from(snow.step(&[], &[]))
        };
        (
            stage.is_some(),
            scene.picture(SIZE, frame).unwrap().to_vec(),
        )
    };
    for _ in 0..90 {
        step(&mut visit);
    }
    let (_, before) = step(&mut visit);
    assert_eq!(visit.start(size, Some(panel), &[]), Greeting::Clear);
    let (mut gate, mut greeting) = (None, None);
    let after = loop {
        let (staged, picture) = step(&mut visit);
        // The fir stays a moment longer than he does.
        if !visit.running() && !staged {
            break picture;
        }
        let open = visit.stage().is_some_and(|stage| stage.gates[0] > 0.9);
        if open && gate.is_none() {
            gate = Some(picture);
        } else if visit.lantern_raised() && greeting.is_none() {
            greeting = Some(picture);
        }
    };
    let (gate, greeting) = (gate.unwrap(), greeting.unwrap());
    write_png(&gate, "linux_hesper_gate.png");
    write_png(&greeting, "linux_hesper.png");
    write_png(&after, "linux_hesper_after.png");
    let counts = [&before, &gate, &greeting, &after].map(|picture| coloured(picture));
    println!("{counts:?} coloured pixels before, at the gate, greeting and after");
    assert!(counts[0] < 20 && counts[1] > 100 && counts[2] > 200 && counts[3] < 20);
}

#[test]
fn hesper_fades_as_one_picture_and_leaves_what_is_behind_him_alone() {
    let Some(painter) = painter("hesper_fades") else {
        return;
    };
    let mut scene = Scene::new(&painter).unwrap();
    let mut snow = snow();
    snow.set_power_scale(0.0);
    let params = *snow.step(&[], &[]);
    let anchor = [240.0, 320.0];
    let tree = effects_core::tree::Tree {
        enabled: true,
        ..Default::default()
    };
    let stand = tree::Stand {
        base: [250.0, 320.0],
        scale: 1.0,
    };
    let tree = tree::sprites(&tree, &TreeGifts::default(), stand, true, 0.0);
    let petting = Petting {
        approach: 2.1,
        stroke: 0.0,
        crown: [63.0, -30.0],
        size: 1.,
        ground: 0.0,
        breath: 0.0,
    };
    let mut show = |motion, shows: f32, size: [u32; 2]| {
        let visit = VisitFrame {
            pose: sample(motion, false),
            anchor,
            clip: [0.0, SIZE[0] as f32],
            on_dock: false,
            support: [anchor[0] - 7.0, anchor[0] + 7.0, 0.5],
            footprint: None,
        };
        let frame = Frame {
            tree: &tree,
            visitor: Some((visit, shows)),
            ..Frame::from(&params)
        };
        scene.picture(size, frame).unwrap().to_vec()
    };
    let standing = Motion::Stand {
        seconds: 0.0,
        blink: false,
    };
    let finer = SIZE.map(|n| n * 3 / 2);
    // From one figure to the other, coarse and fine, so that his own picture has to grow.
    for (motion, size) in [
        (standing, SIZE),
        (Motion::Pet(petting), SIZE),
        (Motion::Pet(petting), finer),
        (standing, SIZE),
    ] {
        let [none, whole, half, most] = [0.0, 1.0, 0.5, 0.8].map(|shows| show(motion, shows, size));
        assert_ne!(none, whole);
        for (faded, shows) in [(half, 0.5), (most, 0.8)] {
            assert_eq!(premultiplied_check(&faded).1, 0);
            for (i, &is) in faded.iter().enumerate() {
                let [from, to] = [none[i], whole[i]].map(f32::from);
                let be = from + (to - from) * shows;
                assert!(
                    (f32::from(is) - be).abs() <= 3.0,
                    "{size:?} {i}: {is}, not {be}"
                );
            }
        }
    }
    assert!(sample(Motion::Pet(petting), false).behind().is_some());
    write_png(
        &show(Motion::Pet(petting), 0.6, SIZE),
        "linux_hesper_fades.png",
    );
}

#[test]
fn the_cat_sits_between_the_back_and_the_front_of_her_box() {
    let Some(painter) = painter("cozy_box") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    snow.set_power_scale(0.0);
    let mut cat = Cat::new(1, &snow, CatTiming::default());
    cat.set_frames(Some(ginger_or_fixture()));
    let mut desk = Desk::new(f64::from(SIZE[0]), f64::from(SIZE[1]), &[]);
    let (visit, plow) = (Visit::default(), Plow::default());
    let play = Some(Play {
        cat: &mut cat,
        idle: None,
        visit: &visit,
        plow: &plow,
    });
    let layer = ObjectLayer::Behind;
    snow.step_objects_with_cat(&mut desk, layer, &[], 0.0, None, play);
    snow.step(&[], &[]);
    cat.sync_window_surface(&snow);
    let space = cat.place().space;
    let base = [space.x + 0.5 * space.width, f64::from(SIZE[1])];
    let params = *snow.params();
    let mut show = |cozy_box, with_cat: bool| {
        let drawing = cat.visible().filter(|_| with_cat);
        let frame = Frame {
            cozy_box,
            cat: drawing.map(|drawing| Look { drawing, bed: None }),
            ..Frame::from(&params)
        };
        scene.picture(SIZE, frame).unwrap().to_vec()
    };
    let boxed = |inside| Some(atlas::CozyBox::new(base, inside, false));
    let bare = show(None, false);
    let empty = show(boxed(false), false);
    assert_ne!(empty, bare);
    assert_eq!(premultiplied_check(&empty).1, 0);
    assert!(
        show(boxed(true), false) == empty,
        "the layers meet without a seam"
    );
    let [out, within] = [false, true].map(|inside| show(boxed(inside), true));
    write_png(&out, "linux_box_out.png");
    write_png(&within, "linux_box_within.png");
    // The front of the box, low and in the middle: hers when she is out, its own when within.
    let front = Rect::new(base[0] - 10.0, base[1] - 16.0, 20.0, 7.0);
    let differs = |a: &[u8], b: &[u8]| {
        let rows = front.y as usize..(front.y + front.height) as usize;
        let across = front.x as usize..(front.x + front.width) as usize;
        rows.flat_map(|y| across.clone().map(move |x| (y * SIZE[0] as usize + x) * 4))
            .filter(|&i| a[i..i + 4] != b[i..i + 4])
            .count()
    };
    println!(
        "{} pixels of the front change with her outside, {} with her within",
        differs(&out, &empty),
        differs(&within, &empty)
    );
    assert_eq!(differs(&within, &empty), 0);
    if captures_path().join("ginger.mcat").is_file() {
        assert!(differs(&out, &empty) > 70);
    }
    assert!(show(None, false) == bare, "nothing is left of it");
}

/// Without her rendered frames, only a dot of the cat is drawn.
#[test]
fn the_cat_is_drawn_in_the_snow_and_told_how_deep_it_is() {
    let Some(painter) = painter("cat") else {
        return;
    };
    let (mut scene, mut snow) = (Scene::new(&painter).unwrap(), snow());
    let mut desk = Desk::new(f64::from(SIZE[0]), f64::from(SIZE[1]), &[]);
    let mut cat = Cat::new(1, &snow, CatTiming::default());
    cat.set_frames(Some(ginger_or_fixture()));
    let (visit, plow) = (Visit::default(), Plow::default());
    let (mut told, mut picture) = (0, Vec::new());
    for frame in 1..=300 {
        let now = f64::from(frame) / f64::from(FPS);
        let play = Some(Play {
            cat: &mut cat,
            idle: None,
            visit: &visit,
            plow: &plow,
        });
        let scooped = Some(scene.scooped());
        snow.step_objects_with_cat(&mut desk, ObjectLayer::Behind, &[], now, scooped, play);
        snow.step(&[], &[]);
        cat.sync_window_surface(&snow);
        let bed = cat.bed_frame(snow.params(), snow.frame());
        let look = cat.visible().map(|drawing| Look {
            drawing,
            bed: Some(bed.upper_slot()),
        });
        let frame = Frame {
            cat: look,
            ..Frame::from(snow.params())
        };
        let drawn = look.is_some_and(|look| look.drawing.preview_frame().is_some());
        picture = scene.picture(SIZE, frame).unwrap().to_vec();
        if drawn {
            told += 1;
            cat.set_bed(&scene.bed(), bed);
        }
    }
    write_png(&picture, "linux_cat.png");
    println!("told of the snow {told} times");
    assert!(told > 250);
    let floor = scene.bed()[0];
    // The floor has a column every two points.
    assert!(floor[..240].iter().filter(|&&h| h > 0).count() > 120);
    if captures_path().join("ginger.mcat").is_file() {
        let space = cat.place().space;
        let body = Rect::new(space.x + 24.0, space.y + 16.0, space.width - 48.0, 30.0);
        let fur = cover(&picture, body);
        println!("she covers {fur:.3} of {body:?}");
        assert!(fur > 0.4);
    }
}
