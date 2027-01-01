use super::*;
use effects_core::objects::{Desk, Saved};
use effects_render::cat::testing;

fn save_on(name: &str, width: usize, mut pixels: Vec<u8>, sky: [u8; 3], ground: usize) {
    for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
        let bg = if i / width >= ground {
            [213, 165, 103]
        } else {
            sky
        };
        for c in 0..3 {
            assert!(p[c] <= p[3]);
            p[c] += ((255 - u16::from(p[3])) * u16::from(bg[c]) / 255) as u8;
        }
        p[3] = 255;
    }
    save(name, width, pixels.len() / (4 * width), &pixels);
}

#[test]
fn still_cozy_box_on_the_floor_is_seamless_and_releases_its_texture() {
    for scale in [1, 2, 3] {
        let canvas = Canvas::sized(scale, 160, 80);
        let blank = canvas.pixels();
        assert!(canvas.scene.cozy_box_gpu.borrow().get().is_none());
        canvas
            .scene
            .set_cozy_box(Some([80., 80.]), 1., false, false);
        let pixels = canvas.pixels();
        assert!(canvas.scene.tree_gpu.get().is_none());
        assert!(canvas.scene.cozy_box_gpu.borrow().get().is_some());
        for y in 56 * scale..71 * scale {
            for x in 41 * scale..119 * scale {
                let a = pixels[(y * 160 * scale + x) * 4 + 3];
                assert!(a >= 245, "at ({x},{y}) alpha {a} on {scale}x");
            }
        }
        if scale == 3 {
            for (name, bg) in [("light", [249, 245, 237]), ("dark", [75, 46, 26])] {
                save_on(
                    &format!("cozy_box_floor_{name}"),
                    160 * scale,
                    pixels.clone(),
                    bg,
                    80 * scale,
                );
            }
        }
        canvas.scene.set_cozy_box(None, 1., false, false);
        assert!(canvas.scene.cozy_box_gpu.borrow().get().is_none());
        assert!(blank == canvas.pixels());
    }
}

#[test]
fn still_cozy_box_shares_the_dock_with_tree_and_ball() {
    let mut canvas = Canvas::sized(2, 400, 300);
    let dock = Rect::new(15., 244., 370., 56.);
    let mut snow = Snow::new(400., 300., DENSITIES[0].1, 30.);
    snow.set_dock(Some(dock));
    let mut desk = Desk::new(
        400.,
        300.,
        &[Saved {
            x: 340.,
            radii: vec![18.],
        }],
    );
    desk.set_tree(true, true);
    desk.set_cozy_box(true);
    desk.step_on_desktop(1., Some(dock), &[]);
    let base = desk.cozy_box_base().unwrap();
    assert_eq!(base[1], dock.y);
    snow.set_desktop(&mut desk, effects_core::ObjectLayer::Behind);
    canvas.params = *snow.step(&[], &[]);
    canvas.params.count = 0;
    canvas.scene.set_tree(FULL, desk.tree_base(), 1., 0., true);
    canvas.scene.set_cozy_box(Some(base), 1., false, false);
    let pixels = canvas.pixels();
    save_on("cozy_box_dock", 800, pixels, [138, 85, 55], 488);
}

#[test]
fn still_cozy_box_places_the_cat_between_the_cushion_and_the_blanket() {
    testing::require_cat_frames!();
    let mut studio = crate::snow::cat::Studio::new(effects_core::CatCoat::Ginger);
    let canvas = Canvas::sized(3, 160, 105);
    let base = Some([80., 91.]);
    canvas.scene.set_cozy_box(base, 1., false, false);
    let empty = canvas.pixels();
    for (track, name) in [("sleep", "sleep"), ("rest", "sit")] {
        let (bgra, size, origin) = studio.still((track, 0.5), 6., false);
        canvas.scene.set_cat_quad_frame(
            size,
            &bgra,
            size.map(|v| v as f32 / 6.),
            origin,
            [85.5, 74.1],
            [[0.; 4]; 2],
        );
        canvas.scene.set_cozy_box(base, 1., true, false);
        let inside = canvas.pixels();
        canvas.scene.set_cozy_box(base, 1., false, false);
        let outside = canvas.pixels();
        assert!(inside != outside && inside != empty);
        for y in 75 * 3..80 * 3 {
            let i = (y * 480 + 60 * 3) * 4;
            assert!(inside[i..i + 40 * 3 * 4] == empty[i..i + 40 * 3 * 4]);
        }
        save_on(&format!("cozy_box_{name}"), 480, inside, [138, 85, 55], 273);
    }
}

#[test]
fn the_box_has_its_own_window_layer_and_the_plow_passes_behind() {
    let mut canvas = Canvas::new(2);
    let mut snow = Snow::new(W as f32, H as f32, DENSITIES[0].1, 30.);
    let window = Window {
        id: 1,
        frame: Rect::new(0., 110., 180., 130.),
        seen: 0.,
    };
    canvas.params = *snow.step(&[window], &[]);
    canvas.params.count = 0;
    for front in [false, true] {
        canvas.params.stand_flags = u32::from(!front);
        canvas.scene.set_cozy_box(Some(BASE), 1., false, front);
        assert_eq!(
            pixel(&canvas.pixels(), 96., 220.)[3],
            if front { 255 } else { 0 }
        );
    }
    canvas.params.rects = 0;
    canvas.scene.set_cozy_box(Some(BASE), 1., false, false);
    let alone = canvas.pixels();
    canvas.scene.set_plow(Some(effects_core::plow::Pose {
        anchor: [96., 232.],
        clip: [0., W as f32],
        wheel: 0.,
        lift: 0.,
        bob: 0.,
        beacon: 1.,
        opacity: 1.,
        reduced: false,
    }));
    let both = canvas.pixels();
    assert!(both != alone);
    let mut covered = 0;
    for (alone, both) in alone.chunks_exact(4).zip(both.chunks_exact(4)) {
        if alone[3] == 255 {
            assert!(alone.iter().zip(both).all(|(a, b)| a.abs_diff(*b) <= 1));
            covered += 1;
        }
    }
    assert!(covered > 1000);
}
