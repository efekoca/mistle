//! The part of the CPU budget that doesn't depend on the machine: how often a frame reaches the GPU.
use super::*;
use effects_core::SnowmanStyle;
use effects_core::tree::Tree;
use std::sync::MutexGuard;

/// The desk is one for the whole process.
struct Desktop(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Desktop {
    fn empty() -> Self {
        let guard = crate::hit::PROFILE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        clear();
        Self(guard)
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        clear();
    }
}

fn clear() {
    crate::hit::load(None);
    let (tree, style) = (Tree::default(), SnowmanStyle::default());
    crate::hit::set_objects(tree, 100, ObjectLayer::default(), style);
}

/// Runs `frames` ticks, each after the GPU has let go of the last surface. The vsync times lie in
/// the past, so no tick sleeps until its commit moment.
fn run(ticker: &Ticker, frames: usize) {
    for i in 0..frames {
        ticker.frame(CACurrentMediaTime() - 60. + i as f64 / 30.);
        let fence = ticker.ivars().queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
    }
}

fn counts(ticker: &Ticker) -> [usize; 2] {
    let s = ticker.ivars();
    [s.target.acquisitions.get(), s.scene.submissions.get()]
}

#[test]
fn a_paused_display_takes_no_surface_and_submits_nothing() {
    let _desktop = Desktop::empty();
    for scale in [1, 2, 3] {
        let stage = Stage::new([192, 144], scale, 30, None);
        let ticker = Ticker::new(stage.display(0, Windows::default()));
        let paused = &ticker.ivars().paused;

        paused.store(true, Relaxed);
        run(&ticker, 60);
        assert_eq!(counts(&ticker), [0, 0], "before the first frame, {scale}x");

        paused.store(false, Relaxed);
        run(&ticker, 1);
        paused.store(true, Relaxed);
        run(&ticker, 60);
        assert_eq!(counts(&ticker), [1, 1], "after a frame, {scale}x");
    }
}

#[test]
fn a_frame_submits_once_however_much_is_on_the_desktop() {
    let _desktop = Desktop::empty();
    let size = [640, 360];
    let bare = Ticker::new(Stage::new(size, 1, 30, None).display(0, Windows::default()));
    run(&bare, 20);
    assert_eq!(counts(&bare), [20, 20]);

    let dock = Some(Rect::new(80., 310., 480., 50.));
    let window = Window {
        id: 42,
        frame: Rect::new(20., 20., 180., 90.),
        seen: 0.,
    };
    let windows = Windows::default();
    windows.lock().unwrap().snapshot.windows.push(window);
    let tree = Tree {
        enabled: true,
        ..Tree::default()
    };
    crate::hit::set_objects(tree, 100, ObjectLayer::Moving, SnowmanStyle::TopHat);
    let mut stage = Stage::new(size, 2, 30, dock);
    stage.snow.set_power_scale(1.);
    let mut display = stage.display(1, windows);
    display.frame = Cell::new(Rect::new(0., 0., 640., 360.));
    display.power_scale = Cell::new(1.);
    crate::hit::desk(&display.key, [640., 360.], |desk, _, _, _| {
        for x in [120., 260., 320.] {
            desk.make_snowball(x, dock, &[window], true).unwrap();
        }
        desk.stack_snowballs(dock, &[window]).unwrap();
    });
    let full = Ticker::new(display);
    run(&full, 20);
    assert_eq!(counts(&full), [20, 20]);

    let params = *full.ivars().snow.borrow().params();
    assert!(params.count > 0, "no snow");
    assert!(params.surface[DOCK].width > 0., "no Dock");
    assert!(
        params.surface[1..DOCK].iter().any(|s| s.width > 0.),
        "no window"
    );
    assert_eq!(params.ball_count, 3, "a snowball and a snowman of two");
    crate::hit::desk(&full.ivars().key, [640., 360.], |desk, _, _, _| {
        assert_ne!(desk.snowman_heads(), 0);
        assert!(desk.tree_base().is_some());
    });
}

#[test]
fn a_frame_without_a_free_surface_is_skipped() {
    let _desktop = Desktop::empty();
    let mut stage = Stage::new([192, 144], 1, 30, None);
    let device = MTLCreateSystemDefaultDevice().unwrap();
    stage.target = Target::new(&device, CGSize::new(0., 144.), 1.);
    let ticker = Ticker::new(stage.display(0, Windows::default()));
    run(&ticker, 10);
    assert_eq!(counts(&ticker), [0, 0]);
}

#[test]
fn only_the_held_display_follows_the_hand_through_landing() {
    let _desktop = Desktop::empty();
    let screen =
        |i| Ticker::new(Stage::new([320, 240], 1, 30, None).display(i, Windows::default()));
    let (a, b) = (screen(0), screen(1));
    for t in [&a, &b] {
        run(t, 1);
        assert_eq!(t.ivars().rate(30., true), 30.);
    }
    let s = a.ivars();
    crate::hit::desk(&s.key, [320., 240.], |d, _, _, _| {
        assert!(d.add(120.));
        assert!(d.grab([120., 232.], 0.));
        d.drag([140., 100.], 0.2);
    });
    run(&a, 1);
    assert_eq!(s.rate(30., true), 120.);
    assert_eq!(s.rate(30., false), 30.);
    assert_eq!(b.ivars().rate(30., true), 30.);
    s.pausing.store(true, Relaxed);
    assert_eq!(s.rate(30., true), 30.);
    s.pausing.store(false, Relaxed);
    crate::hit::desk(&s.key, [320., 240.], |d, _, _, _| d.release(0.5));
    run(&a, 1);
    assert_eq!(s.rate(60., true), 120.);
    run(&a, 20);
    assert_eq!(s.rate(60., true), 60.);
    assert_eq!(counts(&a), [23, 23]);
    assert_eq!(counts(&b), [1, 1]);
}
