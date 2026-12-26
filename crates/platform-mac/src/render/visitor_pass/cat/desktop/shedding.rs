use super::*;

const FPS: usize = 30;
const WIDTH: usize = 208;
const HEIGHT: usize = 152;
const SCALE: usize = 2;

fn advance(
    stage: &mut Stage,
    desk: &mut Desk,
    windows: &[Window],
    now: f64,
    idle: Option<IdleSample>,
) -> State {
    stage.scene.with_cat(|resident| {
        let cat = resident.unwrap();
        stage.snow.step_objects_with_cat(
            desk,
            ObjectLayer::Moving,
            windows,
            now,
            Some(0),
            Some(effects_render::cat::Play {
                cat,
                idle,
                visit: &stage.visit,
                plow: &Plow::default(),
            }),
        );
        cat.state()
    })
}

#[test]
fn a_full_coat_leaves_the_cat_and_reaches_the_bed() {
    let path = std::env::var_os("MISTLE_SHED_BGRA");
    let _ = testing::require_cat_frames!(path.is_some());
    for shot in ["shake", "calm", "pickup", "window"] {
        if path.is_some()
            && std::env::var("MISTLE_SHED_SHOT").unwrap_or_else(|_| "shake".into()) != shot
        {
            continue;
        }
        let mut recording = path
            .as_ref()
            .map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
        let mut stage = Stage::new([WIDTH, HEIGHT], SCALE, FPS, None);
        stage.snow.set_reduce_motion(shot == "calm");
        let mut desk = Desk::new(WIDTH as f64, HEIGHT as f64, &[]);
        resident(
            &stage,
            CatCoat::Black,
            CatTiming {
                snow_fill: 200,
                ..Default::default()
            },
        );
        let window = Window {
            id: 42,
            frame: Rect::new(0., 78., 140., 64.),
            seen: 0.,
        };
        let windows = if shot == "window" {
            std::slice::from_ref(&window)
        } else {
            &[]
        };
        stage.snow.set_pointer(0., [76., 127.]);
        stage.step_cat(&mut desk, 0.);
        stage.draw(&[]);
        if shot == "window" {
            let target = stage.cat_target();
            let [head, ..] = stage.cat_parts(&target);
            desk.set_cat(Some(target));
            assert!(desk.grab(head, 0.));
            desk.drag([head[0] + 92. - target.anchor[0], head[1] - 74.], 0.1);
            desk.release(0.1);
            for i in 0..3 * FPS {
                advance(
                    &mut stage,
                    &mut desk,
                    windows,
                    0.1 + i as f64 / FPS as f64,
                    None,
                );
                stage.snow.step(windows, &[]);
                stage.scene.sync_cat_window(&stage.snow);
            }
            stage
                .scene
                .with_cat(|cat| assert_eq!(cat.unwrap().drawing.uniforms.anchor, [92., 78.]));
        }
        // Fill the coat while busy, then stop the weather so every airborne
        // white pixel in the recording comes from the resident.
        stage
            .snow
            .set_density(DENSITIES[effects_core::DEFAULT_DENSITY].1);
        stage.snow.set_power_scale(1.);
        for i in 0..10 {
            assert_eq!(
                advance(
                    &mut stage,
                    &mut desk,
                    windows,
                    4. + i as f64 / FPS as f64,
                    None
                ),
                State::Sit
            );
        }
        stage.snow.set_power_scale(0.);
        let mut pile = vec![stage.pile([5 * 256; COLS])];
        if shot == "window" {
            let mut edge = stage.pile([4 * 256; COLS]);
            edge.2 = 1;
            pile.push(edge);
        }
        let mut grip = [0.; 2];
        let mut peak = 0;
        let mut visible = 0;
        let mut slots = 0;
        for i in 0..48 {
            let now = 5. + i as f64 / FPS as f64;
            if shot == "pickup" && i >= 5 {
                if i == 5 {
                    let target = stage.cat_target();
                    [grip, ..] = stage.cat_parts(&target);
                    desk.set_cat(Some(target));
                    assert!(desk.grab(grip, now));
                }
                let t = ((i - 4) as f64 / 16.).min(1.);
                let lift = t * t * (3. - 2. * t);
                desk.drag([grip[0] + 25. * lift, grip[1] - 61. * lift], now);
            }
            let idle = if i < 5 || shot == "pickup" {
                None
            } else {
                IDLE
            };
            let state = advance(&mut stage, &mut desk, windows, now, idle);
            if i == 12 {
                assert_eq!(
                    state,
                    match shot {
                        "pickup" => State::Carried,
                        "calm" => State::Sit,
                        _ => State::Shake,
                    }
                );
            }
            stage.draw_with_windows(if i == 0 { &pile } else { &[] }, windows);
            let (width, pixels) = stage.target.front_pixels();
            assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
            let frame = stage.snow.shatter_frame();
            if let Some(powder) = frame.powder {
                peak = peak.max(powder.count);
                for p in &powder.items[..powder.count as usize] {
                    let [x, y, _, soft] = p.pos_size;
                    let offset = [y, x].map(|v| (v * SCALE as f32) as usize);
                    let offset = (offset[0] * width + offset[1]) * 4;
                    if soft < 0.7 && pixels[offset..offset + 3].iter().all(|&v| v > 135) {
                        visible += 1;
                    }
                }
            }
            if let Some(deposits) = frame.deposits {
                for d in &deposits.items[..deposits.count as usize] {
                    slots |= 1 << d.slot;
                }
            }
            if let Some(out) = &mut recording {
                out.write_all(&pixels).unwrap();
            }
        }
        assert!(
            peak > 10 && visible > 50,
            "{shot}: {peak} peak, {visible} visible"
        );
        assert_eq!(slots, if shot == "window" { 3 } else { 1 }, "{shot}");
        assert!(!stage.snow.has_active_shatter());
        assert!(stage.snow.shatter_frame().is_empty());
        assert!(stage.snow.shatter_deposited_area() > 5.);
    }
}
