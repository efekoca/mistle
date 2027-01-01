//! Offscreen visits use the same clock, Metal surface and layer order as the menu.
use super::*;
use effects_core::visit::{Frame, SCALE};
use effects_core::visitor::{Motion, sample};
use effects_core::weather::Chosen;
use effects_render::{COLS, DOCK};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};
use std::io::{BufWriter, Write};
use std::ptr::NonNull;

mod cat;
mod physics;
mod star_path;
mod submissions;
mod window;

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
        crate::dock::set_snow_dock(&mut snow, dock);
        snow.step(&[], &[]);
        let scene = Scene::new(&device);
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
            work_area: Cell::new(Rect::new(0., 0., w, h)),
            windows,
            screen: Cell::new(index),
            key: index.to_string().into(),
            local: RefCell::default(),
            plow: RefCell::default(),
            ambient: RefCell::default(),
            paused: Arc::default(),
            pausing: Arc::default(),
            enabled: Arc::new(AtomicBool::new(true)),
            previous_pointer: Cell::default(),
            hover: Cell::default(),
            weather: Cell::new(Chosen::DEFAULT.at(0., 1.)),
            reduce_motion: Cell::new(false),
            power_scale: Cell::new(0.),
            phase: Cell::new(0.),
            refresh: Cell::new(120.),
            following: Cell::new(false),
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
        self.draw_with_windows(piles, &[]);
    }

    fn draw_with_windows(
        &mut self,
        piles: &[(Buffer, usize, usize)],
        windows: &[effects_core::Window],
    ) {
        self.snow.step(windows, &[]);
        self.scene.set_shatter(self.snow.shatter_frame());
        self.scene.sync_cat_window(&self.snow);
        let params = self.snow.params();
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

    fn landing(&self, x: f32, on_dock: bool, weight: f32) -> Frame {
        let stride = (15. * SCALE) as f32;
        let [width, floor] = self.snow.params().screen;
        let y = if on_dock {
            self.dock.unwrap().y as f32
        } else {
            floor
        };
        Frame {
            pose: sample(Motion::Walk { distance: 0. }, false),
            anchor: [x - stride / 2., y],
            clip: [0., width],
            on_dock,
            support: [x - stride, x, weight],
            footprint: Some(x),
        }
    }

    // Keep the edges at rest so only the step can move snow.
    fn dock_bed(&self, depth: u32) -> [u32; COLS] {
        let n = self.dock.unwrap().width as usize / 2;
        let mut pile = [0; COLS];
        for (i, h) in pile[..n].iter_mut().enumerate() {
            *h = depth.min((i + 1).min(n - i) as u32 * 128);
        }
        pile
    }

    fn crown(&mut self, depth: u32) -> usize {
        let seed = self.pile([depth * 256; COLS]);
        self.draw(&[seed]);
        self.top()
    }

    fn top(&self) -> usize {
        let (width, pixels) = self.target.front_pixels();
        pixels
            .chunks_exact(4 * width)
            .position(|row| row.chunks_exact(4).any(|p| p[3] > 180))
            .unwrap()
    }
}

#[test]
fn an_overlay_without_surfaces_never_takes_a_visit_or_the_cat() {
    let mut first = Stage::new([256, 128], 1, 30, None);
    first.target = Target::new(&first.queue.device(), CGSize::new(0., 128.), 1.);
    let bad = first.display(0, Windows::default());
    let good = Stage::new([256, 128], 1, 30, None).display(1, Windows::default());
    let screens = [&bad, &good];
    for event in [Event::Hesper, Event::Plow] {
        try_start_event(event, screens.into_iter(), None).unwrap();
        assert_eq!(bad.running(), None);
        assert_eq!(good.running(), Some(event));
        good.cancel_events();
    }
    good.update_cat_in(
        screens.into_iter(),
        &good.snow.borrow(),
        None,
        effects_core::CatCoat::Black,
    );
    assert!(good.scene.has_cat());
}

#[test]
fn queued_requests_share_one_visit_and_never_choose_a_fading_display() {
    let windows = Windows::default();
    let screens = [0, 1].map(|i| Stage::new([256, 128], 1, 30, None).display(i, windows.clone()));
    let request = |event| try_start_event(event, screens.iter(), None);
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
    windows
        .lock()
        .unwrap()
        .snapshot
        .windows
        .push(effects_core::Window {
            id: 1,
            frame: Rect::new(0., 0., 256., 128.),
            seen: 0.,
        });
    second.paused.store(true, Relaxed);
    request(Event::Hesper).unwrap();
    assert_eq!(first.running(), Some(Event::Hesper));
    assert_eq!(second.running(), None);
    first.cancel_events();
    first.pausing.store(true, Relaxed);
    assert!(request(Event::Hesper).unwrap_err().contains("resume"));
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
            let step = stage.landing(101., shelf.is_some(), 0.5);
            let bed = |stage: &mut Stage, pt: u32| {
                let pile = if shelf.is_some() {
                    stage.dock_bed(pt * 256)
                } else {
                    [pt * 256; COLS]
                };
                let seed = stage.pile(pile);
                stage.draw(&[seed]);
                stage.target.front_pixels().1
            };
            let plant = |stage: &mut Stage| {
                stage.snow.set_visit(Some(&step));
                for _ in 0..3 {
                    stage.draw(&[]);
                }
                stage.snow.set_visit(None);
            };
            let bare = bed(&mut stage, 0);
            plant(&mut stage);
            assert!(
                bare == stage.target.front_pixels().1,
                "a print appeared on bare ground"
            );
            let covered = bed(&mut stage, 9);
            let blank = bed(&mut stage, 6);
            plant(&mut stage);
            // Allow the loose shoulders to settle without replacing the pile.
            for _ in 0..30 {
                stage.draw(&[]);
            }
            let fresh = stage.target.front_pixels().1;
            let base = (if shelf.is_some() { 96 } else { 144 }) * scale;
            let mut hollow = false;
            let mut banks = [false; 2];
            for (i, (a, b)) in blank.chunks_exact(4).zip(fresh.chunks_exact(4)).enumerate() {
                if a != b {
                    let x = i % (200 * scale);
                    let y = i / (200 * scale);
                    // Include displaced snow, settling and the cubic surface filter.
                    assert!(x.abs_diff(101 * scale) <= 14 * scale, "x {x}");
                    assert!((base - 9 * scale..base).contains(&y), "y {y}");
                    if (100 * scale..102 * scale).contains(&x) {
                        hollow |= a[3].saturating_sub(b[3]) > 32;
                    } else if b[3].saturating_sub(a[3]) > 16 {
                        banks[usize::from(x > 101 * scale)] = true;
                    }
                }
            }
            assert!(
                hollow && banks == [true, true],
                "hollow {hollow}, banks {banks:?}, {scale}x"
            );
            stage.draw(&[]);
            assert!(
                fresh == stage.target.front_pixels().1,
                "the settled print slid"
            );
            assert!(covered == bed(&mut stage, 9));
            assert!(blank == bed(&mut stage, 6), "an old print reappeared");
        }
    }
}

#[test]
fn boots_rise_with_the_bed_on_the_dock_and_the_floor() {
    let half_step = (7.5 * SCALE) as f32;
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
            support: [96. - half_step, 96. + half_step, 0.5],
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
                (shift - (depth as f32 - 0.35)).abs() <= 0.5,
                "rise {shift} on {depth} pt"
            );
        }
    }
}

#[test]
fn dock_snow_does_not_lift_a_boot_past_the_visible_bed() {
    // At a 13.8 pt step, the planted soles either side of the 88 pt stop
    // land at x = 25.9 and 163.9 near the two rounded corners.
    for (width, dock, radius, x, expected) in [
        (192, Rect::new(24., 96., 142., 48.), 16., 25.9, 0.),
        (192, Rect::new(24., 96., 142., 48.), 16., 163.9, 0.),
        // Six points into a 10 pt radius, the 12 pt bed rises about 4 pt
        // before sole overlap. At a 16 pt radius that snow is still below the lip.
        (192, Rect::new(19.9, 96., 150.2, 48.), 10., 25.9, 3.65),
        (192, Rect::new(19.9, 96., 150.2, 48.), 16., 25.9, 0.),
        // The wider arc lifts the sole further in, at ten points from its edge.
        (192, Rect::new(15.9, 96., 158.2, 48.), 10., 25.9, 11.65),
        (192, Rect::new(15.9, 96., 158.2, 48.), 16., 25.9, 3.94),
        // A Dock wider than 2048 pt stretches its columns and keeps its snow to the end.
        (2220, Rect::new(8., 96., 2200., 48.), 16., 2101.5, 11.65),
    ] {
        let mut stage = Stage::new([width, 144], 2, 60, Some(dock));
        stage.snow.set_dock_glass([0.; 3], radius);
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
        // Measure the hat at full opacity even during the entry and exit ramps.
        stage.scene.set_visitor_opacity(1.);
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
    let mut pressing = false;
    stage.visit.start([384., 216.], None, &[]);
    let frames = fps * if reduced { 24 } else { 18 };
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
        steps += usize::from(!pressing && p.foot_load > 0.);
        pressing = p.foot_load > 0.;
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
            assert!(moving && solid(185) >= 25 * scale);
            assert!(solid(64) < 10 * scale);
        }
        if i == frames {
            assert!(!moving && !stage.visit.running());
            assert_eq!(p.boots, [0.; 4]);
            assert_eq!(p.foot_load, 0.);
            assert!(solid(185) < 10 * scale);
        }
        if let Some(out) = &mut file {
            out.write_all(&pixels).unwrap();
        }
    }
    if let Some(out) = &mut file {
        out.flush().unwrap();
    }
    assert_eq!(steps, 27);
}
