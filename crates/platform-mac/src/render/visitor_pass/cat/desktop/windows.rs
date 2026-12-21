use super::*;

fn tick(stage: &mut Stage, desk: &mut Desk, windows: &[Window], now: f64) -> State {
    let state = stage.scene.with_cat(|resident| {
        let cat = resident.unwrap();
        stage.snow.step_objects_with_cat(
            desk,
            ObjectLayer::Moving,
            windows,
            now,
            Some(0),
            Some(effects_render::cat::Play {
                cat,
                idle: None,
                visit: &stage.visit,
                plow: &Plow::default(),
            }),
        );
        assert!(cat.drawing.preview_frame().is_some());
        cat.state()
    });
    stage.snow.step(windows, &[]);
    stage.scene.sync_cat_window(&stage.snow);
    state
}

fn draw(stage: &Stage, piles: &[(Buffer, usize, usize)]) {
    draw_with_params(stage, piles, stage.snow.params());
}

fn draw_with_params(
    stage: &Stage,
    piles: &[(Buffer, usize, usize)],
    params: &effects_render::Params,
) {
    assert!(stage.target.present(|texture| stage.scene.render(
        &stage.queue,
        texture,
        params,
        piles,
    )));
    let fence = stage.queue.commandBuffer().unwrap();
    fence.commit();
    fence.waitUntilCompleted();
    assert_eq!(
        fence.status(),
        objc2_metal::MTLCommandBufferStatus::Completed
    );
}

fn perched(hz: usize, timing: CatTiming) -> (Stage, Desk, [Window; 1]) {
    let mut stage = Stage::new([480, 240], 2, hz, None);
    let mut desk = Desk::new(480., 240., &[]);
    resident(&stage, CatCoat::Black, timing);
    let windows = [Window {
        id: 42,
        frame: Rect::new(20., 96., 280., 120.),
        seen: 0.,
    }];
    stage.snow.set_pointer(0., [148., 216.]);
    tick(&mut stage, &mut desk, &[], 0.);
    draw(&stage, &[]);
    let target = stage.cat_target();
    let head = target.parts()[0].center;
    desk.set_cat(Some(target));
    assert!(desk.grab(head, 0.));
    desk.drag([head[0] + 160. - target.anchor[0], head[1] - 144.], 0.1);
    desk.release(0.1);
    for i in 0..3 * hz {
        tick(&mut stage, &mut desk, &windows, 0.1 + i as f64 / hz as f64);
    }
    (stage, desk, windows)
}

fn dragged_window(hz: usize) -> (Stage, Desk) {
    let (mut stage, mut desk, mut windows) = perched(hz, CatTiming::default());
    for i in 0..hz / 5 {
        windows[0].frame.x += 22.;
        tick(&mut stage, &mut desk, &windows, 3.1 + i as f64 / hz as f64);
        draw(&stage, &[]);
    }
    assert_eq!(stage.snow.params().fade, 1.);
    stage
        .snow
        .set_pointer(3.3, [windows[0].frame.x + 140., 84.]);
    assert_eq!(stage.cat_target().anchor, [windows[0].frame.x + 140., 96.]);
    (stage, desk)
}

fn opaque(pixels: &[u8]) -> usize {
    pixels.chunks_exact(4).filter(|p| p[3] > 200).count()
}

#[test]
fn closing_a_dragged_window_keeps_the_black_cat_visible_throughout_the_fall() {
    if !source().is_dir() {
        return;
    }
    for hz in [15, 30, 60] {
        let (mut stage, mut desk) = dragged_window(hz);
        for i in 0..=3 * hz / 5 {
            let state = tick(&mut stage, &mut desk, &[], 3.3 + i as f64 / hz as f64);
            if i == 0 {
                assert_eq!(state, State::Land);
                assert_eq!(stage.snow.params().fade, 1.);
            }
            draw(&stage, &[]);
            let pixels = stage.target.front_pixels().1;
            // Same layer, pose and window masks, without the drag fade.
            let mut reference = *stage.snow.params();
            assert_eq!(reference.foreground_balls, 0);
            reference.fade = 0.;
            draw_with_params(&stage, &[], &reference);
            let expected = stage.target.front_pixels().1;
            let count = opaque(&pixels);
            assert!(
                count > 3000 && pixels == expected,
                "{hz} Hz frame {i}: {count}/{}",
                opaque(&expected)
            );
            if i == hz / 15 {
                let target = stage.cat_target();
                let head = target.parts()[0].center;
                assert!(faded_at(stage.snow.params(), head));
                assert!(target.hit_rect(head).is_some());
            }
        }
        assert_eq!(stage.snow.params().fade, 0.);
    }
}

#[test]
fn another_window_still_masks_and_fades_the_falling_cat() {
    if !source().is_dir() {
        return;
    }
    let (mut stage, mut desk) = dragged_window(30);
    let mut cover = [Window {
        id: 7,
        frame: Rect::new(292., 0., 180., 240.),
        seen: 0.,
    }];
    assert_eq!(tick(&mut stage, &mut desk, &cover, 3.3), State::Land);
    draw(&stage, &[]);
    let (width, pixels) = stage.target.front_pixels();
    assert!(opaque(&pixels) > 500);
    assert!(
        pixels
            .chunks_exact(width * 4)
            .all(|row| row[292 * 2 * 4..].iter().all(|&v| v == 0))
    );

    // Move the real mask clear of the cat, leaving only the new drag fade.
    cover[0].frame.x += 60.;
    tick(&mut stage, &mut desk, &cover, 3.3 + 1. / 30.);
    draw(&stage, &[]);
    assert!(stage.target.front_pixels().1.iter().all(|&v| v == 0));
    let target = stage.cat_target();
    let head = target.parts()[0].center;
    assert!(faded_at(stage.snow.params(), head));
    assert!(target.hit_rect(head).is_none());
    let mut reference = *stage.snow.params();
    reference.fade = 0.;
    draw_with_params(&stage, &[], &reference);
    assert!(opaque(&stage.target.front_pixels().1) > 3000);
}

#[test]
fn dragging_a_window_over_a_grounded_cat_keeps_the_normal_fade_in_both_styles() {
    for captured in [false, true] {
        let mut stage = Stage::new([320, 240], 2, 30, None);
        if captured {
            if !source().is_dir() {
                return;
            }
            resident(&stage, CatCoat::Black, CatTiming::default());
            stage.step_cat(&mut Desk::new(320., 240., &[]), 0.);
        } else {
            sit(&stage, CatCoat::Black);
        }
        stage.draw(&[]);
        let clear = stage.target.front_pixels().1;
        assert!(opaque(&clear) > 2000);
        let mut windows = [Window {
            id: 42,
            frame: Rect::new(0., 0., 220., 240.),
            seen: 0.,
        }];
        for i in 0..=4 {
            windows[0].frame.x = f64::from(i) * 50.;
            stage.draw_with_windows(&[], &windows);
        }
        assert_eq!(stage.snow.params().fade, 1.);
        assert!(stage.target.front_pixels().1.iter().all(|&v| v == 0));
        stage.draw(&[]);
        assert!(stage.target.front_pixels().1.iter().all(|&v| v == 0));
        for _ in 0..18 {
            stage.snow.step(&[], &[]);
        }
        stage.draw(&[]);
        assert!(stage.target.front_pixels().1 == clear);
    }
}

#[test]
fn window_pile_lifts_the_captured_cat_and_its_hit_region_through_a_drag() {
    if !source().is_dir() {
        return;
    }
    let dock = Rect::new(40., 192., 336., 48.);
    let mut stage = Stage::new([480, 240], 2, 30, Some(dock));
    let mut desk = Desk::new(480., 240., &[]);
    resident(&stage, CatCoat::Black, CatTiming::default());
    stage.snow.set_pointer(0., [148., 166.]);
    tick(&mut stage, &mut desk, &[], 0.);
    draw(&stage, &[]);
    let target = stage.cat_target();
    let head = target.parts()[0].center;
    desk.set_cat(Some(target));
    assert!(desk.grab(head, 0.));
    desk.drag([head[0] + 210. - target.anchor[0], head[1] - 92.], 0.1);
    desk.release(0.1);

    let mut windows = [
        Window {
            id: 9,
            frame: Rect::new(358., 86., 120., 120.),
            seen: 0.,
        },
        Window {
            id: 42,
            frame: Rect::new(72., 104., 270., 104.),
            seen: 0.,
        },
    ];
    // Neither window had a slot when mouse-up was consumed.
    assert_eq!(tick(&mut stage, &mut desk, &windows, 0.1), State::Land);
    assert_eq!(
        stage
            .scene
            .with_cat(|cat| { cat.unwrap().bed_frame(stage.snow.params()).upper_slot() }),
        2
    );
    draw(&stage, &[]);
    for i in 1..=90 {
        tick(&mut stage, &mut desk, &windows, 0.1 + f64::from(i) / 30.);
    }
    stage.snow.set_pointer(3.1, [210., 72.]);
    draw(&stage, &[]);
    let bare = stage.top();
    let mut pile = stage.pile([10 * 256; COLS]);
    pile.2 = 2;
    tick(&mut stage, &mut desk, &windows, 3.1 + 1. / 30.);
    draw(&stage, &[pile]);
    let rise = (bare - stage.top()) as f64 / 2.;
    assert!((rise - 7.).abs() <= 1., "Metal lift {rise}");
    tick(&mut stage, &mut desk, &windows, 3.17);
    let lifted = stage.cat_target();
    assert_eq!(lifted.anchor, [210., 97.]);
    assert!(lifted.hit_rect(lifted.parts()[0].center).is_some());

    for i in 1..=5 {
        windows[1].frame.x += 18.;
        tick(&mut stage, &mut desk, &windows, 3.17 + f64::from(i) / 30.);
        draw(&stage, &[]);
    }
    assert_eq!(stage.snow.params().fade, 1.);
    stage.snow.set_pointer(3.35, [300., 72.]);
    let moved = stage.cat_target();
    assert_eq!(moved.anchor[0], 300.);
    let head = moved.parts()[0].center;
    assert!(faded_at(stage.snow.params(), head));
    assert!(moved.hit_rect(head).is_some());
    desk.set_cat(Some(moved));
    let hover = desktop_hover(
        &desk,
        head,
        &windows,
        Some(dock),
        ObjectLayer::Moving,
        stage.snow.params(),
    );
    assert_eq!(hover.unwrap().kind, crate::hit::HitKind::Cat);
    let (width, pixels) = stage.target.front_pixels();
    let at = (2. * head[1]) as usize * width + (2. * head[0]) as usize;
    assert!(pixels[4 * at + 3] > 200);
    // Falling off the window starts at the snow surface, even when the
    // just-closed slot is spilling its pile in this same frame.
    assert_eq!(tick(&mut stage, &mut desk, &windows[..1], 3.4), State::Land);
    let anchor = stage
        .scene
        .with_cat(|cat| cat.unwrap().drawing.uniforms.anchor);
    assert_eq!(anchor, [300., 97.]);
    draw(&stage, &[]);
    for i in 1..=45 {
        tick(
            &mut stage,
            &mut desk,
            &windows[..1],
            3.4 + f64::from(i) / 30.,
        );
    }
    let anchor = stage
        .scene
        .with_cat(|cat| cat.unwrap().drawing.uniforms.anchor);
    assert_eq!(anchor, [300., 192.]);
}

#[test]
fn black_coat_keeps_its_snow_mask_when_a_window_closes() {
    if !source().is_dir() {
        return;
    }
    let (mut stage, mut desk, windows) = perched(
        30,
        CatTiming {
            snow_fill: 1,
            ..Default::default()
        },
    );
    // Deposit one coat without drawing free flakes into the comparison.
    stage.snow.set_power_scale(1.);
    assert_eq!(tick(&mut stage, &mut desk, &windows, 3.1), State::Sit);
    stage.snow.set_power_scale(0.);
    stage.snow.set_pointer(3.1, [160., 84.]);
    assert_eq!(stage.cat_target().anchor, [160., 96.]);
    for i in 0..=6 {
        assert_eq!(
            tick(&mut stage, &mut desk, &[], 3.2 + f64::from(i) / 30.),
            State::Land
        );
        if !matches!(i, 2 | 6) {
            continue;
        }
        draw(&stage, &[]);
        let (width, pixels) = stage.target.front_pixels();
        assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
        let target = stage.cat_target();
        assert!(target.anchor[1] > 96. && target.anchor[1] < 240.);
        stage.scene.with_cat(|cat| {
            let drawing = &cat.unwrap().drawing;
            let (id, frame) = drawing.preview_frame().unwrap();
            let [w, h] = FrameSet::SIZE;
            let (body, snow) = frame.split_at(w * (h / 3) * 4);
            let [x, y] = std::array::from_fn(|k| {
                ((drawing.uniforms.anchor[k] + drawing.vertices()[0].world[k]) * 2.).round()
                    as usize
            });
            let (mut dark, mut mask, mut white) = (0, 0, 0);
            for (j, (fur, grain)) in body.chunks_exact(4).zip(snow.chunks_exact(4)).enumerate() {
                let at = ((y + j / w) * width + x + j % w) * 4;
                let p = &pixels[at..at + 4];
                if grain[3] >= 200 {
                    mask += 1;
                    white += usize::from(p[3] > 180 && p[0] > 160 && p[1] > 140);
                } else if fur[3] == 255 && grain[3] == 0 {
                    dark += usize::from(p[3] > 200 && p[2] < 100);
                }
            }
            assert!(
                dark > 3000 && mask > 50 && white * 10 >= mask * 9,
                "frame {id}: black={dark} snow={white}/{mask}"
            );
        });
    }
}
