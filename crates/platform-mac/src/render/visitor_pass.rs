//! Offscreen visits use the same clock, Metal surface and layer order as the menu.
use super::*;
use effects_core::visit::Frame;
use effects_core::visitor::{Motion, sample};
use effects_render::{COLS, DOCK};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};
use std::io::{BufWriter, Write};
use std::ptr::NonNull;

struct Stage {
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    scene: Scene,
    snow: Snow,
    visit: Visit,
    dock: Option<Rect>,
}

impl Stage {
    fn new([w, h]: [usize; 2], scale: usize, fps: usize, dock: Option<Rect>) -> Self {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let size = CGSize::new((w * scale) as f64, (h * scale) as f64);
        let target = Target::new(&device, size, scale as f64);
        let mut snow = Snow::new(w as f32, h as f32, DENSITIES[0].1, fps as f32);
        snow.set_power_scale(0.);
        snow.set_dock(dock);
        snow.step(&[], &[]);
        let scene = Scene::new(&device, &queue, snow.params());
        Self {
            queue,
            target,
            scene,
            snow,
            visit: Visit::default(),
            dock,
        }
    }

    fn display(self, index: usize, windows: Windows) -> ScreenRender {
        let [w, h] = self.snow.params().screen.map(f64::from);
        ScreenRender {
            queue: self.queue,
            target: self.target,
            scene: self.scene,
            snow: RefCell::new(self.snow),
            visit: RefCell::new(self.visit),
            dock: Arc::new(Mutex::new(self.dock)),
            frame: Cell::new(Rect::new(index as f64 * w, 0., w, h)),
            windows,
            screen: Cell::new(index),
            key: index.to_string(),
            local: RefCell::default(),
            plow: RefCell::default(),
            ambient: RefCell::default(),
            paused: Arc::default(),
            pausing: Arc::default(),
            hover: Cell::default(),
            density: Cell::new(0),
            wind: Cell::new(0),
            reduce_motion: Cell::new(false),
            power_scale: Cell::new(0.),
            phase: 0.,
            interval: Cell::new(1. / 30.),
            last_commit: Cell::new(0.),
        }
    }

    fn pile(&self, columns: [u32; COLS]) -> (Buffer, usize, usize) {
        let buf = unsafe {
            self.queue.device().newBufferWithBytes_length_options(
                NonNull::from(&columns).cast(),
                size_of_val(&columns),
                MTLResourceOptions::StorageModeShared,
            )
        }
        .unwrap();
        (buf, 0, if self.dock.is_some() { DOCK } else { 0 })
    }

    fn draw(&mut self, piles: &[(Buffer, usize, usize)]) {
        let params = self.snow.step(&[], &[]);
        assert!(self.target.present(|texture| self.scene.render(
            &self.queue,
            texture,
            params,
            piles
        )));
        let fence = self.queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        assert_eq!(self.scene.scooped(), 0);
    }

    fn crown(&mut self, depth: u32) -> usize {
        let seed = self.pile([depth * 256; COLS]);
        self.draw(&[seed]);
        let (width, pixels) = self.target.front_pixels();
        pixels
            .chunks_exact(4 * width)
            .position(|row| row.chunks_exact(4).any(|p| p[3] > 180))
            .unwrap()
    }
}

#[test]
fn queued_requests_share_one_visit_and_never_choose_a_fading_display() {
    let windows = Windows::default();
    let screens = [0, 1].map(|i| Stage::new([256, 128], 1, 30, None).display(i, windows.clone()));
    let request = |event| try_start_event(event, screens.iter());
    let [first, second] = &screens;
    first.pausing.store(true, Relaxed);
    request(Event::Hesper).unwrap();
    assert_eq!(first.running(), None);
    assert_eq!(second.running(), Some(Event::Hesper));
    assert!(request(Event::Plow).unwrap_err().contains("Hesper"));
    first.pausing.store(false, Relaxed);
    request(Event::Hesper).unwrap();
    assert_eq!(first.running(), None, "duplicate invitation");
    second.cancel_events();
    request(Event::Plow).unwrap();
    assert!(request(Event::Hesper).unwrap_err().contains("snowplow"));
    assert!(screens.iter().all(|s| s.running() == Some(Event::Plow)));
    first.cancel_events();
    assert!(request(Event::Hesper).is_err());
    second.cancel_events();

    // A window covers the full width of the first display only.
    windows.lock().unwrap().windows.push(effects_core::Window {
        id: 1,
        frame: Rect::new(0., 0., 256., 128.),
        seen: 0.,
    });
    second.paused.store(true, Relaxed);
    assert!(request(Event::Hesper).unwrap_err().contains("room"));
    first.pausing.store(true, Relaxed);
    assert!(request(Event::Plow).unwrap_err().contains("resume"));
    first.pausing.store(false, Relaxed);
    second.paused.store(false, Relaxed);
    request(Event::Hesper).unwrap();
    assert_eq!(first.running(), None);
    assert_eq!(second.running(), Some(Event::Hesper));
    assert!(advance_visit(
        &second.scene,
        &mut second.snow.borrow_mut(),
        &mut second.visit.borrow_mut(),
        None,
        false
    ));
    assert_ne!(second.snow.borrow().params().boots, [0.; 4]);
    second.cancel_events();
    assert_eq!(second.running(), None);
    assert_eq!(second.snow.borrow().params().boots, [0.; 4]);
}

#[test]
fn pressed_snow_is_local_and_fresh_snow_cannot_reveal_a_buried_print() {
    let dock = Rect::new(20., 96., 160., 48.);
    for scale in [1, 2, 3] {
        for shelf in [None, Some(dock)] {
            let mut stage = Stage::new([200, 144], scale, 30, shelf);
            let step = Frame {
                pose: sample(Motion::Walk { distance: 0. }, false),
                anchor: [92.5, 144.],
                clip: [0., 200.],
                on_dock: shelf.is_some(),
                support: [85., 100., 0.5],
                footprint: Some(100.),
            };
            // Render the same bed in each sample, including its tapered edges.
            let mut bed = |pt: u32, landing: bool| {
                let seed = stage.pile([pt * 256; COLS]);
                stage.snow.set_visit(landing.then_some(&step));
                stage.draw(&[seed]);
                stage.target.front_pixels().1
            };
            assert!(
                bed(0, false) == bed(0, true),
                "a print appeared on bare ground"
            );
            let blank = bed(6, false);
            let covered = bed(9, false);
            let fresh = bed(6, true);
            let mut changed = 0;
            let base = (if shelf.is_some() { 96 } else { 144 }) * scale;
            for (i, (a, b)) in blank.chunks_exact(4).zip(fresh.chunks_exact(4)).enumerate() {
                if a != b {
                    let x = i % (200 * scale);
                    let y = i / (200 * scale);
                    assert!((95 * scale..105 * scale).contains(&x), "x {x}");
                    assert!((base - 8 * scale..base).contains(&y), "y {y}");
                    changed += 1;
                }
            }
            assert!(changed >= 6 * scale * scale);
            assert!(fresh == bed(6, false), "a print slid after the foot lifted");
            assert!(covered == bed(9, false));
            assert!(blank == bed(6, false), "an old print reappeared");
        }
    }
}

#[test]
fn boots_rise_with_the_bed_on_the_dock_and_the_floor() {
    for dock in [None, Some(Rect::new(8., 96., 176., 48.))] {
        let mut stage = Stage::new([192, 144], 2, 30, dock);
        let y = if dock.is_some() { 96. } else { 144. };
        let frame = Frame {
            pose: sample(
                Motion::Stand {
                    seconds: 0.,
                    blink: false,
                },
                false,
            ),
            anchor: [96., y],
            clip: [0., 192.],
            on_dock: dock.is_some(),
            support: [89., 103., 0.5],
            footprint: None,
        };
        stage
            .scene
            .set_visitor(Some(frame.pose), frame.anchor, frame.clip);
        stage.snow.set_visit(Some(&frame));
        let bare = stage.crown(0);
        for depth in [4, 10, if dock.is_some() { 12 } else { 22 }] {
            let shift = (bare - stage.crown(depth)) as f32 * 0.5;
            assert!(
                (shift - (depth as f32 - 1.6)).abs() <= 0.5,
                "rise {shift} on {depth} pt"
            );
        }
    }
}

#[test]
fn dock_snow_does_not_lift_a_boot_past_the_visible_bed() {
    for (width, dock, x, expected) in [
        (192, Rect::new(18.5, 96., 155., 48.), 20.5, 0.),
        (192, Rect::new(18.5, 96., 155., 48.), 170.5, 0.),
        // Six points in, the 12 pt bed rises about 4 pt before compression.
        (192, Rect::new(14.5, 96., 163., 48.), 20.5, 2.4),
        // The Dock continues beyond its last stored column.
        (2220, Rect::new(8., 96., 2200., 48.), 2097.5, 0.),
    ] {
        let mut stage = Stage::new([width, 144], 2, 60, Some(dock));
        stage.visit.start([width as f64, 144.], Some(dock), &[]);
        loop {
            assert!(advance_visit(
                &stage.scene,
                &mut stage.snow,
                &mut stage.visit,
                Some(dock),
                false
            ));
            let [left, right, weight, _] = stage.snow.params().boots;
            if (left + (right - left) * weight - x).abs() < 0.01 {
                break;
            }
        }
        let bare = stage.crown(0);
        let snowy = stage.crown(12);
        let rise = (bare as f32 - snowy as f32) * 0.5;
        assert!(
            (rise - expected).abs() <= 0.5,
            "sole at {x}, crown {bare} -> {snowy}, rise {rise} pt"
        );
    }
}

#[test]
fn arrival_greeting_and_exit() {
    let mut file = std::env::var_os("MISTLE_VISITOR_FRAMES")
        .map(|path| BufWriter::new(std::fs::File::create(path).unwrap()));
    let exporting = file.is_some();
    let (scale, fps) = if exporting { (3, 60) } else { (2, 15) };
    let mut stage = Stage::new([384, 216], scale, fps, None);
    let reduced = exporting && std::env::var_os("MISTLE_VISITOR_REDUCED").is_some();
    if exporting {
        stage.snow.set_wind(WINDS[0].1);
        stage.snow.set_reduce_motion(reduced);
        stage.snow.set_power_scale(0.055);
    }
    let seed = stage.pile(std::array::from_fn(|i| {
        let x = i as f32;
        ((5.3 + 0.55 * (x * 0.28).cos() + 0.6 * (x * 0.1).sin()) * 256.) as u32
    }));
    let initial = [seed];
    let mut steps = 0;
    stage.visit.start([384., 216.], None, &[]);
    let frames = fps * if reduced { 24 } else { 16 };
    for i in 1..=frames {
        let moving = advance_visit(
            &stage.scene,
            &mut stage.snow,
            &mut stage.visit,
            None,
            reduced,
        );
        stage.draw(if i == 1 { &initial } else { &[] });
        let p = stage.snow.params();
        steps += usize::from(p.foot_slot == 0);
        if i != frames / 2 && i != frames && !exporting {
            continue;
        }
        let (width, pixels) = stage.target.front_pixels();
        let solid = |x: usize| {
            (130 * scale..200 * scale)
                .filter(|y| pixels[(width * y + x * scale) * 4 + 3] > 180)
                .count()
        };
        if i == frames / 2 {
            assert!(moving && solid(184) >= 25 * scale);
            assert!(solid(64) < 10 * scale);
        }
        if i == frames {
            assert!(!moving && !stage.visit.running());
            assert_eq!(p.boots, [0.; 4]);
            assert_eq!(p.foot_slot, effects_render::SLOTS as u32);
            assert!(solid(184) < 10 * scale);
        }
        if let Some(out) = &mut file {
            out.write_all(&pixels).unwrap();
        }
    }
    if let Some(out) = &mut file {
        out.flush().unwrap();
    }
    assert_eq!(steps, 25);
}
