use super::*;
use effects_core::plow::Plow;
use effects_core::visit::{Arrival, CatPlace, Plan};
use std::fs::File;

#[test]
#[ignore = "streams raw Metal frames to scripts/art/star-path-video.sh"]
fn record() {
    const FPS: usize = 60;
    let count =
        std::env::var_os("MISTLE_STAR_PATH_COUNT").expect("run scripts/art/star-path-video.sh");
    let mut output = File::options().write(true).open("/dev/fd/3").unwrap();
    let mut frames = 0;
    let mut capture = |stage: &Stage, copies: usize| {
        let (width, pixels) = stage.target.front_pixels();
        assert_eq!(width, 1200);
        assert_eq!(pixels.len(), 1200 * 432 * 4);
        for _ in 0..copies {
            output.write_all(&pixels).unwrap();
        }
        frames += copies;
    };

    let dock = Some(Rect::new(56., 115., 288., 29.));
    let mut stage = Stage::new([400, 144], 3, FPS, dock);
    let size = stage.snow.params().screen.map(f64::from);
    let bed = stage.dock_bed(6 * 256);
    stage.draw(&[stage.pile(bed)]);
    capture(&stage, FPS * 30 / 100);

    stage.visit.start(size, dock, &[]);
    assert!(stage.visit.running());
    let mut contacts = 0;
    let mut pressing = false;
    loop {
        let visiting = advance_visit(&stage.scene, &mut stage.snow, &mut stage.visit, dock, false);
        stage.draw(&[]);
        capture(&stage, 1);
        let loaded = stage.snow.params().foot_load > 0.;
        contacts += usize::from(loaded && !pressing);
        pressing = loaded;
        if !visiting {
            break;
        }
    }
    assert!(!stage.visit.running());
    assert!(contacts >= 19, "{contacts} boot contacts");

    // Start on the next frame, keeping the visitor's tracks in the same Metal buffers.
    let mut truck = Plow::default();
    truck.start(size, dock);
    assert!(truck.running());
    while truck.running() {
        let pass = truck.step(stage.snow.params().dt.into(), size, dock, false, false);
        apply_plow(&stage.scene, &mut stage.snow, pass);
        stage.draw(&[]);
        capture(&stage, 1);
    }
    capture(&stage, FPS * 65 / 100);
    writeln!(File::create_new(count).unwrap(), "{frames}").unwrap();
    eprintln!("{contacts} boot contacts, {frames} frames");
}

// Run real clocks at the display's cadence, but submit only the frames under test.
#[test]
fn both_gates_the_star_and_the_fir_cross_windows_and_stay_premultiplied() {
    let dock = Some(Rect::new(56., 115., 288., 29.));
    for scale in [1, 2, 3] {
        let mut stage = Stage::new([400, 144], scale, 60, dock);
        stage.visit.start([400., 144.], dock, &[]);
        let mut checked = [false; 4];
        for _ in 0..1200 {
            let running =
                advance_visit(&stage.scene, &mut stage.snow, &mut stage.visit, dock, false);
            if !running {
                break;
            }
            let Some(path) = stage.visit.stage() else {
                continue;
            };
            let (sample, x, y) = match path.flight {
                None if path.gates[0] == 1. => (0, 73, 70),
                None if path.gates[1] == 1. => (1, 327, 70),
                Some([t, d]) if (t - d * 0.5).abs() < 0.009 => (2, 198, 92),
                Some([t, d]) if t >= d => (3, 71, 48),
                _ => continue,
            };
            if checked[sample] {
                continue;
            }
            checked[sample] = true;
            let original = *stage.snow.step(&[], &[]);
            let draw = |p: &effects_render::Params| {
                assert!(stage.target.present(|texture| stage.scene.render(
                    &stage.queue,
                    texture,
                    p,
                    &[]
                )));
                let fence = stage.queue.commandBuffer().unwrap();
                fence.commit();
                fence.waitUntilCompleted();
                let (w, pixels) = stage.target.front_pixels();
                assert_eq!(stage.target.premultiplied_check().1, 0);
                pixels
                    .chunks_exact(4 * w)
                    .skip((y - 4) * scale)
                    .take(8 * scale)
                    .flat_map(|row| row.chunks_exact(4).skip((x - 4) * scale).take(8 * scale))
                    .map(|p| p[3])
                    .max()
                    .unwrap()
            };
            let peak = draw(&original);
            assert!(peak > 200, "sample {sample} at {scale}×");
            let mut mask = original;
            let rect = [x as f32 - 36., y as f32 - 36., 72., 72.];
            mask.rect[mask.rects as usize] = rect;
            mask.rects += 1;
            assert_eq!(draw(&mask), peak, "window at sample {sample}");
            mask = original;
            mask.fade_rect = rect;
            mask.fade = 1.;
            assert_eq!(draw(&mask), peak, "drag at sample {sample}");
        }
        assert_eq!(checked, [true; 4]);
        for _ in 0..70 {
            apply_plow(&stage.scene, &mut stage.snow, None);
        }
        stage.draw(&[]);
        assert!(stage.target.front_pixels().1.iter().all(|&b| b == 0));
    }
}

#[test]
fn beside_the_dock_a_visit_looks_as_it_does_on_a_dock() {
    let cat = CatPlace {
        space: Rect::new(112., 92., 96., 52.),
        seat: Some(160.),
        size: 1.,
    };
    // The same 288 pt of ground at the same height, first as a Dock, then beside one.
    let mut stages = [
        ([576, 173], Rect::new(0., 144., 288., 29.)),
        ([576, 144], Rect::new(288., 115., 288., 29.)),
    ]
    .map(|([w, h], dock)| {
        let mut stage = Stage::new([w, h], 1, 15, Some(dock));
        let size = [w, h].map(|x| x as f64);
        let plan = Plan::new(size, Some(dock), &[], None, Arrival::Invited).unwrap();
        stage.visit = plan.meet(cat, &[], Some(dock)).start();
        stage
    });
    let (mut visit, mut after) = (0, 0);
    loop {
        let [on, beside] = stages.each_mut().map(|s| {
            let running = s.visit.running();
            if running {
                advance_visit(&s.scene, &mut s.snow, &mut s.visit, s.dock, false);
            } else {
                apply_plow(&s.scene, &mut s.snow, None);
            }
            s.draw(&[]);
            let (width, pixels) = s.target.front_pixels();
            let ground = pixels.chunks_exact(4 * width).take(144);
            let ground: Vec<u8> = ground.flat_map(|row| &row[..4 * 288]).copied().collect();
            (running, ground)
        });
        let frame = visit + after;
        assert_eq!(on.0, beside.0, "frame {frame}");
        let same = on.1.iter().zip(&beside.1).all(|(a, b)| a.abs_diff(*b) <= 1);
        assert!(same, "frame {frame}");
        if on.1.iter().all(|&b| b == 0) {
            break;
        }
        *if on.0 { &mut visit } else { &mut after } += 1;
    }
    // The fir folds after the visit.
    assert!(visit > 200 && after > 12, "{visit} {after}");
}
