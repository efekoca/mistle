//! Headless Metal GPU verification and 60 fps video capture for snowman impact shatter.
use super::*;
use effects_core::objects::ball_snow_area;
use effects_render::{DOCK, premultiplied_check};
use std::io::Write;

const SHATTER_W: usize = 720;
const SHATTER_H: usize = 450;
const SHATTER_SCALE: usize = 2;

struct ShatterStage {
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    scene: Scene,
    snow: Snow,
}

impl ShatterStage {
    fn new(fps: f32) -> Self {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let size = CGSize::new(
            (SHATTER_W * SHATTER_SCALE) as f64,
            (SHATTER_H * SHATTER_SCALE) as f64,
        );
        let mut snow = Snow::new(SHATTER_W as f32, SHATTER_H as f32, DENSITIES[0].1, fps);
        snow.set_power_scale(0.0);
        Self {
            queue: device.newCommandQueue().unwrap(),
            target: Target::new(&device, size, SHATTER_SCALE as f64),
            scene: Scene::new(&device),
            snow,
        }
    }

    fn step_and_render(
        &mut self,
        desk: &mut Desk,
        style: SnowmanStyle,
        layer: ObjectLayer,
        windows: &[Window],
        now: f64,
    ) -> Vec<u8> {
        self.snow.set_snowman_style(style);
        if let Some((peaks, generation)) = self.scene.try_peaks() {
            self.snow.apply_peaks(&peaks, generation);
        }
        let scooped = self.scene.try_scooped();
        self.snow.step_objects(desk, layer, windows, now, scooped);
        self.scene.set_snowmen(desk.snowman_heads(), style);
        self.snow.step(windows, &[]);
        self.scene.set_shatter(self.snow.shatter_frame());
        self.scene.set_heap_generation(self.snow.heap_generation());
        let p = self.snow.params();
        assert!(
            self.target
                .present(|texture| self.scene.render(&self.queue, texture, p, &[]))
        );
        let fence = self.queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        self.target.front_pixels().1
    }

    fn slot_area(&self, slot: usize) -> f64 {
        let heights = self.scene.test_heights(&self.queue);
        let sum: u64 = heights[slot].iter().map(|&h| u64::from(h)).sum();
        let col_w = 2.0_f64.max(f64::from(self.snow.params().surface[slot].width) / 1024.0);
        (sum as f64) * col_w / 256.0
    }
}

#[test]
fn gpu_shatter_conserves_heightfield_snow_is_premultiplied_and_rollable_again() {
    let radii = [26.0, 18.0, 12.0];
    let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();

    // 1. Low drop leaves heightfield empty and snowman intact.
    let mut low_stage = ShatterStage::new(60.0);
    let mut low_desk = Desk::new(
        SHATTER_W as f64,
        SHATTER_H as f64,
        &[Saved {
            x: 360.0,
            radii: radii.to_vec(),
        }],
    );
    low_stage.step_and_render(
        &mut low_desk,
        SnowmanStyle::TopHat,
        ObjectLayer::Moving,
        &[],
        0.0,
    );
    let b = low_desk.balls().next().unwrap();
    assert!(low_desk.grab([b.x, b.y], 0.0));
    low_desk.drag([360.0, b.y - 140.0], 0.1);
    low_desk.release(0.5);
    for frame in 1..=90 {
        let px = low_stage.step_and_render(
            &mut low_desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &[],
            0.5 + f64::from(frame) / 60.0,
        );
        assert_eq!(premultiplied_check(&px).1, 0);
    }
    assert_eq!(low_desk.saved().len(), 1);
    assert_eq!(low_stage.slot_area(0), 0.0);

    // 2. High drop on floor shatters, conserves snow mass on GPU, and can be rolled into a ball!
    let mut floor_stage = ShatterStage::new(60.0);
    let mut floor_desk = Desk::new(
        SHATTER_W as f64,
        SHATTER_H as f64,
        &[Saved {
            x: 360.0,
            radii: radii.to_vec(),
        }],
    );
    floor_stage.step_and_render(
        &mut floor_desk,
        SnowmanStyle::TopHat,
        ObjectLayer::Moving,
        &[],
        0.0,
    );
    let b = floor_desk.balls().next().unwrap();
    assert!(floor_desk.grab([b.x, b.y], 0.0));
    floor_desk.drag([360.0, b.y - 250.0], 0.1);
    floor_desk.release(0.5);
    let mut saw_chunks = false;
    let mut saw_powder = false;
    let mut saw_accessories = false;
    for frame in 1..=150 {
        let px = floor_stage.step_and_render(
            &mut floor_desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &[],
            0.5 + f64::from(frame) / 60.0,
        );
        assert_eq!(
            premultiplied_check(&px).1,
            0,
            "non-premultiplied pixel on floor shatter frame {frame}"
        );
        let sf = floor_stage.snow.shatter_frame();
        saw_chunks |= sf.chunks.is_some();
        saw_powder |= sf.powder.is_some();
        saw_accessories |= sf.accessories.is_some();
    }
    assert!(floor_desk.saved().is_empty());
    assert!(saw_chunks && saw_powder && saw_accessories);
    let gpu_area = floor_stage.slot_area(0);
    let ratio = gpu_area / expected;
    assert!(
        (0.95..=1.05).contains(&ratio),
        "GPU floor snow mass mismatch: gpu={gpu_area:.1} expected={expected:.1} ratio={ratio:.3}"
    );

    // User can roll a new snowball through the shattered snow and grow it!
    assert!(floor_desk.add(240.0));
    let start_r = floor_desk.balls().next().unwrap().r;
    floor_stage.step_and_render(
        &mut floor_desk,
        SnowmanStyle::TopHat,
        ObjectLayer::Moving,
        &[],
        3.5,
    );
    let roller = floor_desk.balls().next().unwrap();
    assert!(floor_desk.grab([roller.x, roller.y], 3.5));
    for step in 1..=28 {
        let x = 240.0 + f64::from(step) * 9.0;
        let now = 3.5 + f64::from(step) / 60.0;
        floor_desk.drag([x, SHATTER_H as f64 - 8.0], now);
        floor_stage.step_and_render(
            &mut floor_desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &[],
            now,
        );
    }
    floor_desk.release(4.1);
    for step in 1..=10 {
        floor_stage.step_and_render(
            &mut floor_desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &[],
            4.1 + f64::from(step) / 60.0,
        );
    }
    let grown_r = floor_desk.balls().next().unwrap().r;
    assert!(
        grown_r > start_r + 3.0,
        "rolling over shattered snow should grow the ball: start={start_r} grown={grown_r}"
    );

    // 3. High drop on horizontal Dock joins Dock heightfield.
    let dock = Some(Rect::new(120.0, 392.0, 480.0, 58.0));
    let mut dock_stage = ShatterStage::new(60.0);
    dock_stage.snow.set_dock(dock);
    let mut dock_desk = Desk::new(
        SHATTER_W as f64,
        SHATTER_H as f64,
        &[Saved {
            x: 360.0,
            radii: vec![22.0, 15.0, 10.0],
        }],
    );
    dock_stage.step_and_render(
        &mut dock_desk,
        SnowmanStyle::TopHat,
        ObjectLayer::Moving,
        &[],
        0.0,
    );
    let b = dock_desk.balls().next().unwrap();
    assert!(dock_desk.grab([b.x, b.y], 0.0));
    dock_desk.drag([360.0, b.y - 230.0], 0.1);
    dock_desk.release(0.5);
    for frame in 1..=140 {
        let px = dock_stage.step_and_render(
            &mut dock_desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &[],
            0.5 + f64::from(frame) / 60.0,
        );
        assert_eq!(premultiplied_check(&px).1, 0);
    }
    assert!(dock_stage.slot_area(DOCK) > 500.0);

    // 4. High throw onto window top deposits on window slot 1.
    let window = Window {
        id: 101,
        frame: Rect::new(180.0, 290.0, 360.0, 130.0),
        seen: 0.0,
    };
    let mut win_stage = ShatterStage::new(60.0);
    let mut win_desk = Desk::new(
        SHATTER_W as f64,
        SHATTER_H as f64,
        &[Saved {
            x: 360.0,
            radii: vec![22.0, 15.0, 10.0],
        }],
    );
    win_stage.step_and_render(
        &mut win_desk,
        SnowmanStyle::Beanie,
        ObjectLayer::Moving,
        &[window],
        0.0,
    );
    let b = win_desk.balls().next().unwrap();
    assert!(win_desk.grab([b.x, b.y], 0.0));
    win_desk.drag([360.0, 40.0], 0.1);
    win_desk.release(0.5);
    for frame in 1..=140 {
        let px = win_stage.step_and_render(
            &mut win_desk,
            SnowmanStyle::Beanie,
            ObjectLayer::Moving,
            &[window],
            0.5 + f64::from(frame) / 60.0,
        );
        assert_eq!(premultiplied_check(&px).1, 0);
    }
    assert!(win_stage.slot_area(1) > 500.0);

    // 5. Reduce Motion emits zero powder and conserves the same floor mass on GPU.
    let mut rm_stage = ShatterStage::new(60.0);
    rm_stage.snow.set_reduce_motion(true);
    let mut rm_desk = Desk::new(
        SHATTER_W as f64,
        SHATTER_H as f64,
        &[Saved {
            x: 360.0,
            radii: radii.to_vec(),
        }],
    );
    rm_stage.step_and_render(
        &mut rm_desk,
        SnowmanStyle::TopHat,
        ObjectLayer::Moving,
        &[],
        0.0,
    );
    let b = rm_desk.balls().next().unwrap();
    assert!(rm_desk.grab([b.x, b.y], 0.0));
    rm_desk.drag([360.0, b.y - 250.0], 0.1);
    rm_desk.release(0.5);
    for frame in 1..=110 {
        let px = rm_stage.step_and_render(
            &mut rm_desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &[],
            0.5 + f64::from(frame) / 60.0,
        );
        assert_eq!(premultiplied_check(&px).1, 0);
        assert!(
            rm_stage.snow.shatter_frame().powder.is_none(),
            "Reduce Motion rendered powder on frame {frame}"
        );
    }
    let rm_area = rm_stage.slot_area(0);
    let rm_ratio = rm_area / expected;
    assert!(
        (0.95..=1.05).contains(&rm_ratio),
        "Reduce Motion GPU mass mismatch: rm={rm_area:.1} expected={expected:.1} ratio={rm_ratio:.3}"
    );
}

#[test]
fn gpu_shatter_builds_the_same_packed_heap_at_all_frame_rates() {
    let run = |fps: u32| {
        let radii = vec![26., 18., 12.];
        let expected = radii.iter().map(|&r| ball_snow_area(r)).sum::<f64>();
        let mut stage = ShatterStage::new(fps as f32);
        let mut desk = Desk::new(
            SHATTER_W as f64,
            SHATTER_H as f64,
            &[Saved { x: 360., radii }],
        );
        let render = |stage: &mut ShatterStage, desk: &mut Desk, t| {
            stage.step_and_render(desk, SnowmanStyle::TopHat, ObjectLayer::Moving, &[], t);
        };
        render(&mut stage, &mut desk, 0.);
        let base = desk.balls().next().unwrap();
        assert!(desk.grab([base.x, base.y], 0.));
        desk.drag([base.x, base.y - 250.], 0.1);
        desk.release(0.5);
        let mut history = Vec::new();
        for i in 1..=fps * 2 {
            render(&mut stage, &mut desk, 0.5 + f64::from(i) / f64::from(fps));
            if i % (fps / 15) == 0 {
                history.push(stage.scene.test_heights(&stage.queue)[0]);
            }
        }
        let area = stage.slot_area(0);
        assert!(
            (area - expected).abs() < 0.01,
            "{fps} Hz: {area} vs {expected}"
        );
        let last = history.last().unwrap();
        let peak = *last.iter().max().unwrap();
        assert!(peak > 30 * 256 && last[179] > peak * 9 / 10);
        assert!(last.windows(2).all(|p| p[0].abs_diff(p[1]) <= 370));
        assert!(
            history
                .iter()
                .filter(|row| row[179] > 0 && row[179] < peak)
                .count()
                >= 5
        );
        history
    };
    let reference = run(60);
    for fps in [15, 30] {
        for (i, (got, want)) in run(fps).iter().zip(&reference).enumerate() {
            if let Some(x) = got.iter().zip(want).position(|(a, b)| a != b) {
                panic!("{fps} Hz frame {i} column {x}: {} vs {}", got[x], want[x]);
            }
        }
    }
}

#[test]
fn gpu_shatter_heap_bounds_shrink_to_zero_after_sweeping_floor_dock_and_windows() {
    use effects_render::SLOTS;

    let dock = Some(Rect::new(410.0, 392.0, 180.0, 58.0));
    let windows = [
        Window {
            id: 301,
            frame: Rect::new(20.0, 280.0, 180.0, 80.0),
            seen: 0.0,
        },
        Window {
            id: 302,
            frame: Rect::new(215.0, 280.0, 180.0, 80.0),
            seen: 0.0,
        },
    ];
    let mut stage = ShatterStage::new(60.0);
    stage.snow.set_dock(dock);
    let mut now = 0.0;
    let tick = |stage: &mut ShatterStage, desk: &mut Desk, now: &mut f64| {
        *now += 1.0 / 60.0;
        let px = stage.step_and_render(
            desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &windows,
            *now,
        );
        assert_eq!(premultiplied_check(&px).1, 0);
    };

    // Perform two shatters each on the floor, the Dock and both window tops.
    let drop_shatter = |stage: &mut ShatterStage, x: f64, release_y: f64, now: &mut f64| {
        let mut desk = Desk::new(
            SHATTER_W as f64,
            SHATTER_H as f64,
            &[Saved {
                x,
                radii: vec![20.0, 14.0, 9.0],
            }],
        );
        *now += 1.0 / 60.0;
        stage.step_and_render(
            &mut desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &windows,
            *now,
        );
        let b = desk.balls().next().unwrap();
        assert!(desk.grab([b.x, b.y], *now));
        *now += 0.05;
        desk.drag([x, release_y], *now);
        *now += 0.1;
        desk.release(*now);
        for _ in 0..140 {
            *now += 1.0 / 60.0;
            let px = stage.step_and_render(
                &mut desk,
                SnowmanStyle::TopHat,
                ObjectLayer::Moving,
                &windows,
                *now,
            );
            assert_eq!(premultiplied_check(&px).1, 0);
        }
        assert!(desk.saved().is_empty(), "snowman at x={x} should shatter");
    };

    for _ in 0..2 {
        drop_shatter(&mut stage, 655.0, 60.0, &mut now);
        drop_shatter(&mut stage, 500.0, 50.0, &mut now);
        drop_shatter(&mut stage, 110.0, 30.0, &mut now);
        drop_shatter(&mut stage, 305.0, 30.0, &mut now);
    }

    let mut empty_desk = Desk::new(SHATTER_W as f64, SHATTER_H as f64, &[]);
    tick(&mut stage, &mut empty_desk, &mut now);
    let heap = |s: &ShatterStage, slot: usize| s.snow.params().heap[slot / 4][slot % 4];
    for slot in [0, 1, 2, DOCK] {
        assert!(
            stage.slot_area(slot) > 500.0,
            "expected shattered snow on slot {slot}"
        );
        assert!(
            heap(&stage, slot) > 0.0,
            "expected active heap bound on slot {slot}"
        );
    }
    // Bounds track real GPU peaks rather than accumulating unboundedly to full screen height.
    for slot in [0, 1, 2, DOCK] {
        assert!(
            heap(&stage, slot) < 200.0,
            "slot {slot} heap did not tighten: {}",
            heap(&stage, slot)
        );
    }

    // Sweep every pile clean in passes until all debris has landed and been cleared.
    let sweep_surface =
        |stage: &mut ShatterStage, desk: &mut Desk, x0: f64, x1: f64, y: f64, now: &mut f64| {
            stage.snow.hide_pointer();
            *now += 1.0 / 60.0;
            stage.step_and_render(
                desk,
                SnowmanStyle::TopHat,
                ObjectLayer::Moving,
                &windows,
                *now,
            );
            stage.snow.set_pointer(*now, [x0, y]);
            *now += 1.0 / 60.0;
            stage.step_and_render(
                desk,
                SnowmanStyle::TopHat,
                ObjectLayer::Moving,
                &windows,
                *now,
            );
            // Fast swipe (> 900 pt/s) triggers sweep rather than snowball gather.
            let steps = 5;
            for i in 1..=steps {
                let t = f64::from(i) / f64::from(steps);
                let x = x0 + (x1 - x0) * t;
                *now += 1.0 / 60.0;
                stage.snow.set_pointer(*now, [x, y]);
                stage.step_and_render(
                    desk,
                    SnowmanStyle::TopHat,
                    ObjectLayer::Moving,
                    &windows,
                    *now,
                );
            }
        };

    for _ in 0..4 {
        sweep_surface(&mut stage, &mut empty_desk, 10.0, 210.0, 278.0, &mut now);
        sweep_surface(&mut stage, &mut empty_desk, 205.0, 405.0, 278.0, &mut now);
        sweep_surface(&mut stage, &mut empty_desk, 400.0, 600.0, 390.0, &mut now);
        sweep_surface(&mut stage, &mut empty_desk, 0.0, 720.0, 448.0, &mut now);
        stage.snow.hide_pointer();
        for _ in 0..45 {
            tick(&mut stage, &mut empty_desk, &mut now);
        }
    }

    // Drain any remaining debris lifetime and let the final async readback settle.
    for _ in 0..250 {
        tick(&mut stage, &mut empty_desk, &mut now);
    }
    assert_eq!(stage.snow.params().heap, [[0.0; 4]; SLOTS / 4]);
    // Once all bounds are back to 0, no further peak readbacks are issued on idle frames.
    tick(&mut stage, &mut empty_desk, &mut now);
    assert!(stage.scene.try_peaks().is_none());
    assert_eq!(stage.snow.params().debris, 0);

    // Pointer motion high in empty air above floor, Dock and windows triggers neither sweep nor
    // gather, at both gather speed (500 pt/s) and fast sweep speed (1400 pt/s).
    for (x0, x1, y, dt) in [
        (610.0, 660.0, 410.0, 0.1),  // 40 pt above floor (gather speed)
        (595.0, 710.0, 410.0, 0.08), // 40 pt above floor (sweep speed)
        (430.0, 480.0, 365.0, 0.1),  // 27 pt above Dock (gather speed)
        (420.0, 560.0, 365.0, 0.1),  // 27 pt above Dock (sweep speed)
        (40.0, 180.0, 252.0, 0.1),   // 28 pt above window 1
        (230.0, 370.0, 252.0, 0.1),  // 28 pt above window 2
    ] {
        stage.snow.hide_pointer();
        tick(&mut stage, &mut empty_desk, &mut now);
        stage.snow.set_pointer(now, [x0, y]);
        tick(&mut stage, &mut empty_desk, &mut now);
        now += dt;
        stage.snow.set_pointer(now, [x1, y]);
        stage.step_and_render(
            &mut empty_desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &windows,
            now,
        );
        let p = stage.snow.params();
        assert_eq!(p.sweep_mask, 0, "empty-air sweep at y={y}");
        assert_eq!(p.gather_slot, SLOTS as u32, "empty-air gather at y={y}");
        assert_eq!(p.debris, 0, "empty-air debris at y={y}");
    }
}

/// Renders the impact clips and a 20× snowfall time lapse at 60 fps (`1440×900` premultiplied BGRA) when
/// `MISTLE_SHATTER_FRAMES` is set to a file or FIFO path.
#[test]
#[ignore = "headless 60 fps video capture driven by MISTLE_SHATTER_FRAMES"]
fn capture_shatter_showcase_frames() {
    let path = std::env::var_os("MISTLE_SHATTER_FRAMES").expect("MISTLE_SHATTER_FRAMES");
    let mut out = std::fs::File::create(path).expect("open capture output");
    let ease = |u: f64| u * u * (3.0 - 2.0 * u);

    let mut record_clip = |name: &str,
                           frames: u32,
                           radii: &[f64],
                           start_x: f64,
                           dock: Option<Rect>,
                           windows: &[Window],
                           style: SnowmanStyle,
                           reduce_motion: bool,
                           drag_fn: &dyn Fn(u32, &mut Desk, f64)| {
        let mut stage = ShatterStage::new(60.0);
        stage.snow.set_dock(dock);
        stage.snow.set_reduce_motion(reduce_motion);
        // Subtle ambient snowfall (Very light, power_scale 0.35) keeps the scene alive without clutter.
        stage.snow.set_density(DENSITIES[0].1);
        stage.snow.set_power_scale(0.35);
        let mut desk = Desk::new(
            SHATTER_W as f64,
            SHATTER_H as f64,
            &[Saved {
                x: start_x,
                radii: radii.to_vec(),
            }],
        );
        // Warm up 10 frames so standing snowman & ambient flakes are settled.
        for f in 0..10 {
            stage.step_and_render(
                &mut desk,
                style,
                ObjectLayer::Moving,
                windows,
                f64::from(f) / 60.0,
            );
        }
        for frame in 0..frames {
            let now = 1.0 + f64::from(frame) / 60.0;
            drag_fn(frame, &mut desk, now);
            let px = stage.step_and_render(&mut desk, style, ObjectLayer::Moving, windows, now);
            assert_eq!(premultiplied_check(&px).1, 0, "{name} frame {frame}");
            out.write_all(&px).expect("write frame");
        }
        (stage, desk)
    };

    // Scene 1 (frames 0..180, 3.0s): Low drop (unchanged squash and landing).
    let (s1_stage, s1_desk) = record_clip(
        "low_drop",
        180,
        &[26.0, 18.0, 12.0],
        360.0,
        None,
        &[],
        SnowmanStyle::TopHat,
        false,
        &|frame, desk, now| {
            let y0 = SHATTER_H as f64 - 26.0;
            match frame {
                18 => assert!(desk.grab([360.0, y0], now)),
                19..=54 => {
                    let t = ease(f64::from(frame - 18) / 36.0);
                    desk.drag([360.0, y0 - 135.0 * t], now);
                }
                66 => desk.release(now),
                _ => {}
            }
        },
    );
    assert_eq!(s1_desk.saved().len(), 1);
    assert_eq!(s1_stage.snow.shatter_deposited_area(), 0.0);

    // Scene 2 (frames 180..390, 3.5s): High throw onto the floor.
    let (mut s2_stage, mut s2_desk) = record_clip(
        "high_floor",
        210,
        &[26.0, 18.0, 12.0],
        190.0,
        None,
        &[],
        SnowmanStyle::TopHat,
        false,
        &|frame, desk, now| {
            let y0 = SHATTER_H as f64 - 26.0;
            match frame {
                16 => assert!(desk.grab([190.0, y0], now)),
                17..=52 => {
                    let t = ease(f64::from(frame - 16) / 36.0);
                    desk.drag([190.0 + 80.0 * t, y0 - 290.0 * t], now);
                }
                53..=58 => {
                    // Brisk forward-downward throw landing right near display center.
                    let t = f64::from(frame - 52) / 6.0;
                    desk.drag([270.0 + 30.0 * t, (y0 - 290.0) + 36.0 * t], now);
                }
                59 => desk.release(now),
                _ => {}
            }
        },
    );
    assert!(s2_desk.saved().is_empty());
    assert!(s2_stage.slot_area(0) > 4000.0);

    // Scene 3 (frames 390..600, 3.5s): High throw onto the Dock.
    let dock = Some(Rect::new(110.0, 392.0, 500.0, 58.0));
    let (s3_stage, s3_desk) = record_clip(
        "high_dock",
        210,
        &[20.0, 14.0, 9.0],
        210.0,
        dock,
        &[],
        SnowmanStyle::Beanie,
        false,
        &|frame, desk, now| {
            let y0 = 392.0 - 20.0;
            match frame {
                16 => assert!(desk.grab([210.0, y0], now)),
                17..=52 => {
                    let t = ease(f64::from(frame - 16) / 36.0);
                    desk.drag([210.0 + 75.0 * t, y0 - 260.0 * t], now);
                }
                53..=58 => {
                    let t = f64::from(frame - 52) / 6.0;
                    desk.drag([285.0 + 26.0 * t, (y0 - 260.0) + 34.0 * t], now);
                }
                59 => desk.release(now),
                _ => {}
            }
        },
    );
    assert!(s3_desk.saved().is_empty());
    assert!(
        s3_stage.slot_area(DOCK) > 1500.0,
        "Scene 3 should deposit onto Dock, got {}",
        s3_stage.slot_area(DOCK)
    );

    // Scene 4 (frames 600..810, 3.5s): High throw onto a window top.
    let window = Window {
        id: 202,
        frame: Rect::new(180.0, 290.0, 380.0, 130.0),
        seen: 0.0,
    };
    let (s4_stage, s4_desk) = record_clip(
        "high_window",
        210,
        &[18.0, 12.5, 8.5],
        110.0,
        None,
        &[window],
        SnowmanStyle::TopHat,
        false,
        &|frame, desk, now| {
            let y0 = SHATTER_H as f64 - 18.0;
            match frame {
                16 => assert!(desk.grab([110.0, y0], now)),
                17..=52 => {
                    let t = ease(f64::from(frame - 16) / 36.0);
                    desk.drag([110.0 + 165.0 * t, y0 - 388.0 * t], now);
                }
                53..=58 => {
                    let t = f64::from(frame - 52) / 6.0;
                    desk.drag([275.0 + 20.0 * t, (y0 - 388.0) + 32.0 * t], now);
                }
                59 => desk.release(now),
                _ => {}
            }
        },
    );
    assert!(s4_desk.saved().is_empty());
    assert!(
        s4_stage.slot_area(1) > 1200.0,
        "Scene 4 should deposit onto window top slot 1, got {}",
        s4_stage.slot_area(1)
    );

    // Scene 5 (frames 810..990, 3.0s): Reduce Motion variant.
    let (s5_stage, s5_desk) = record_clip(
        "reduce_motion",
        180,
        &[26.0, 18.0, 12.0],
        360.0,
        None,
        &[],
        SnowmanStyle::TopHat,
        true,
        &|frame, desk, now| {
            let y0 = SHATTER_H as f64 - 26.0;
            match frame {
                16 => assert!(desk.grab([360.0, y0], now)),
                17..=52 => {
                    let t = ease(f64::from(frame - 16) / 36.0);
                    desk.drag([360.0, y0 - 265.0 * t], now);
                }
                62 => desk.release(now),
                _ => {}
            }
        },
    );
    assert!(s5_desk.saved().is_empty());
    assert!(s5_stage.slot_area(0) > 4000.0);

    // Sample the settled floor at 20×. Five ordinary 15 Hz steps per
    // output frame retain flake collisions throughout the time lapse.
    s2_stage.snow.set_fps(15.);
    s2_stage.snow.set_density(DENSITIES[1].1);
    s2_stage.snow.set_power_scale(1.);
    assert_eq!(s2_stage.snow.shatter_settled_accessory_count(), 8);
    for tick in 1..=1350 {
        let px = s2_stage.step_and_render(
            &mut s2_desk,
            SnowmanStyle::TopHat,
            ObjectLayer::Moving,
            &[],
            4.5 + f64::from(tick) / 15.,
        );
        if tick % 5 == 0 {
            assert_eq!(premultiplied_check(&px).1, 0);
            out.write_all(&px).expect("write snowfall");
        }
    }
    assert!(s2_stage.snow.shatter_frame().is_empty());
}
