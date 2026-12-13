//! Frames are made on a dedicated thread, from one display link per screen, and committed a fixed
//! time after vsync: a commit right at vsync races the compositor, which starts ~0.5 ms later, and
//! lands frames a refresh early or late.

use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::DispatchQueue;

use effects_core::objects::{Desk, PlacementError};
use effects_core::screens::{Slot, Snapshot};
use effects_core::{DENSITIES, Rect, WINDS};
use effects_render::Snow;
use effects_render::piles::Ledger;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::{CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::CGEvent;
use objc2_foundation::{NSObject, NSRunLoop, NSRunLoopCommonModes};
use objc2_metal::MTLCommandQueue;
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink, CAFrameRateRange};

use crate::control::{CLEAN, DENSITY, WIND};
use crate::overlay::Target;
use crate::snow::{Buffer, Scene};
use crate::stats::{CHECK_SURFACE, COUNTERS, SURFACE_CHECK, name_thread};
use crate::windows::Windows;

pub(crate) static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);
pub(crate) static POWER_SCALE: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

pub(crate) struct ScreenRender {
    pub queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pub target: Target,
    pub ambient: RefCell<Option<crate::ambient::Frame>>,
    pub scene: Scene,
    pub snow: RefCell<Snow>,
    pub plow: RefCell<effects_core::plow::Plow>,
    /// This screen's place in `NSScreen::screens`; it changes when the screens do.
    pub screen: Cell<usize>,
    pub key: String,
    /// The hit region under the pointer as last told to the main thread, and when.
    pub hover: Cell<Option<(Rect, f64)>>,
    /// Indices into `DENSITIES` and `WINDS` that `snow` uses.
    pub density: Cell<usize>,
    pub wind: Cell<usize>,
    pub reduce_motion: Cell<bool>,
    pub power_scale: Cell<f32>,
    pub windows: Windows,
    pub local: RefCell<Snapshot>,
    /// The Dock on this screen, in its coordinates; the main thread keeps it current.
    pub dock: Arc<Mutex<Option<Rect>>>,
    /// This screen in window list coordinates.
    pub frame: Cell<Rect>,
    /// Seconds after vsync at which a frame is committed.
    pub phase: f64,
    /// Target seconds between frames.
    pub interval: Cell<f64>,
    pub last_commit: Cell<f64>,
    /// Set while the screen is paused: nothing may be drawn or committed.
    pub paused: Arc<AtomicBool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DWRenderTicker"]
    #[ivars = ScreenRender]
    pub(crate) struct Ticker;

    impl Ticker {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            self.frame(link.timestamp());
        }
    }
);

impl Ticker {
    pub fn new(render: ScreenRender) -> Retained<Self> {
        let this = Self::alloc().set_ivars(render);
        unsafe { msg_send![super(this), init] }
    }

    fn frame(&self, vsync: f64) {
        let s = self.ivars();
        if s.paused.load(Relaxed) {
            COUNTERS.paused_ticks.fetch_add(1, Relaxed);
            return;
        }
        if CHECK_SURFACE.swap(false, Relaxed) {
            *SURFACE_CHECK.lock().unwrap() = Some(s.target.premultiplied_check());
        }
        let density = DENSITY.load(Relaxed);
        if s.density.replace(density) != density {
            s.snow.borrow_mut().set_density(DENSITIES[density].1);
        }
        let wind = WIND.load(Relaxed);
        if s.wind.replace(wind) != wind {
            s.snow.borrow_mut().set_wind(WINDS[wind].1);
        }
        s.snow.borrow_mut().set_clean_windows(CLEAN.load(Relaxed));
        let reduce = REDUCE_MOTION.load(Relaxed);
        if s.reduce_motion.replace(reduce) != reduce {
            s.snow.borrow_mut().set_reduce_motion(reduce);
        }
        let scale = f32::from_bits(POWER_SCALE.load(Relaxed));
        if s.power_scale.replace(scale) != scale {
            s.snow.borrow_mut().set_power_scale(scale);
        }
        let wait = vsync + s.phase - CACurrentMediaTime();
        if wait > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
        if s.paused.load(Relaxed) {
            COUNTERS.paused_ticks.fetch_add(1, Relaxed);
            return;
        }
        let (screen, frame) = (s.screen.get(), s.frame.get());
        let drawn = s.target.present_if(|texture| {
            let mut local = s.local.borrow_mut();
            s.windows.lock().unwrap().project(&frame, &mut local);
            let Snapshot {
                windows,
                held,
                minimised,
                trail,
            } = &mut *local;
            let dock = *s.dock.lock().unwrap();
            let pointer = CGEvent::new(None).map(|event| {
                let at = CGEvent::location(Some(&event));
                [at.x - frame.x, at.y - frame.y]
            });
            let active = || !s.paused.load(Relaxed);
            let retry = || LEDGER.with_borrow(|l| l.retry(screen, &s.snow.borrow()));
            if !active() || !s.scene.resume(&s.queue, active, retry) {
                return false;
            }
            let mut snow = s.snow.borrow_mut();
            // Only with more than one screen may a pile change screen.
            let shared = LINKS.with(|l| l.borrow().len() > 1);
            let incoming = if shared {
                let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
                LEDGER.with(|l| l.borrow().before(screen, &mut snow, &ids))
            } else {
                Vec::new()
            };
            for &id in minimised.iter() {
                snow.spill(id);
            }
            snow.set_dock(dock);
            let now = CACurrentMediaTime();
            let size = snow.params().screen.map(f64::from);
            let dt = f64::from(snow.params().dt);
            let mut plow = s.plow.borrow_mut();
            let was_running = plow.running();
            let automatic = crate::control::PLOW_AUTO.load(Relaxed) && scale >= 1.0;
            let pass = plow.step(dt, size, dock, automatic, reduce);
            drop(plow);
            if was_running != pass.is_some() {
                update_plow_status();
            }
            apply_plow(&s.scene, &mut snow, pass);
            let (holding, under, settled, tree, base, tree_scale) =
                crate::hit::desk(&s.key, size, |desk, tree| {
                    desk.gain(effects_render::scooped_area(s.scene.scooped()));
                    let settled = desk.step_on_desktop(dt, dock, windows);
                    let scoop = desk.take_scoop();
                    snow.set_objects(desk.balls(), scoop);
                    snow.set_dock_scoop(desk.take_dock_scoop());
                    let under = pointer.and_then(|at| hit_region(desk, at, windows, dock));
                    (
                        desk.holding(),
                        under,
                        settled,
                        tree,
                        desk.tree_base(),
                        desk.tree_scale(),
                    )
                });
            s.scene
                .set_tree(tree, base, tree_scale, now, reduce || scale < 1.0);
            match pointer {
                Some(_) if holding => snow.hide_pointer(),
                Some(at) => snow.set_pointer(now, at),
                None => {}
            }
            tell_hover(s, under, frame, now);
            if settled {
                DispatchQueue::main().exec_async(crate::hit::save);
            }
            snow.track(trail.make_contiguous());
            snow.step(windows, held);
            let copies = Ledger::copies(&incoming, &snow);
            if !s
                .scene
                .render_while(&s.queue, texture, snow.params(), &copies, active)
            {
                return false;
            }
            if shared {
                let now = CACurrentMediaTime();
                LEDGER.with(|l| l.borrow_mut().after(screen, &snow, s.scene.piles(), now));
            }
            active()
        });
        if !drawn {
            if s.paused.load(Relaxed) {
                COUNTERS.paused_ticks.fetch_add(1, Relaxed);
            } else {
                COUNTERS.skipped.fetch_add(1, Relaxed);
            }
            return;
        }
        if s.paused.load(Relaxed) {
            COUNTERS.paused_frames.fetch_add(1, Relaxed);
        }
        COUNTERS.frames.fetch_add(1, Relaxed);
        let now = CACurrentMediaTime();
        let last = s.last_commit.replace(now);
        if last > 0.0 {
            COUNTERS.intervals.fetch_add(1, Relaxed);
            // Commits sit on refresh boundaries; a one-refresh slip at 60 Hz is exactly 1.5x.
            if now - last >= 1.5 * s.interval.get() - 0.001 {
                COUNTERS.late.fetch_add(1, Relaxed);
            }
        }
        if let Some(frame) = s.ambient.borrow_mut().as_mut() {
            frame.draw(&s.scene, &s.queue, &s.paused, vsync, scale);
        }
    }
}

/// The Arc identifies this screen even if another display was unplugged mid-transition.
pub(crate) fn set_ambient(gate: Arc<AtomicBool>, frame: Option<crate::ambient::Frame>) {
    let frame = Cell::new(frame);
    on_render_thread(move || {
        LINKS.with_borrow(|links| {
            if let Some(s) = links
                .iter()
                .map(|(_, t)| t.ivars())
                .find(|s| Arc::ptr_eq(&s.paused, &gate))
            {
                s.ambient.replace(frame.take());
            }
        });
    });
}

fn hit_region(
    desk: &Desk,
    at: [f64; 2],
    windows: &[effects_core::Window],
    dock: Option<Rect>,
) -> Option<Rect> {
    if desk.holding() {
        return None;
    }
    // Keep this in front-to-back order, the reverse of the drawing pass.
    let area = desk
        .ball_at(at)
        .map(|b| {
            Rect::new(
                b.x - b.r - 2.0,
                b.y - b.r - 2.0,
                2.0 * b.r + 4.0,
                2.0 * b.r + 4.0,
            )
        })
        .or_else(|| desk.tree_hit(at))?;
    if windows.iter().any(|w| w.frame.contains(at)) || dock.is_some_and(|r| r.contains(at)) {
        return None;
    }
    Some(area)
}

fn tell_hover(s: &ScreenRender, area: Option<Rect>, screen: Rect, now: f64) {
    if hover_due(s.hover.get(), area, now) {
        s.hover.set(area.map(|b| (b, now)));
        let key = s.key.clone();
        let paused = s.paused.clone();
        DispatchQueue::main().exec_async(move || {
            if !paused.load(Relaxed) {
                crate::hit::hover(key, screen, area);
            }
        });
    }
}

/// When the object under the pointer changes, and again every second while there is one: a screen
/// stopped in between hid the panel.
fn hover_due(last: Option<(Rect, f64)>, area: Option<Rect>, now: f64) -> bool {
    match (last, area) {
        (None, None) => false,
        (Some((was, at)), Some(area)) => was != area || now - at > 1.0,
        _ => true,
    }
}

/// Core Animation and Metal objects may be used from any thread; the bindings don't mark them
/// `Send`.
struct AssertSend<T>(T);
unsafe impl<T> Send for AssertSend<T> {}
unsafe impl<T> Sync for AssertSend<T> {}

static RUN_LOOP: OnceLock<AssertSend<CFRetained<CFRunLoop>>> = OnceLock::new();

pub(crate) type Link = (Retained<CADisplayLink>, Retained<Ticker>);

thread_local! {
    /// The render thread's display links, one per screen.
    static LINKS: RefCell<Vec<Link>> = const { RefCell::new(Vec::new()) };
    static LEDGER: RefCell<Ledger<Buffer>> = RefCell::new(Ledger::default());
}

pub(crate) fn frame_rate(fps: f32) -> CAFrameRateRange {
    CAFrameRateRange {
        minimum: fps,
        maximum: fps,
        preferred: fps,
    }
}

pub(crate) fn set_fps(fps: f32) {
    on_render_thread(move || {
        LINKS.with_borrow(|links| {
            for (link, ticker) in links {
                link.setPreferredFrameRateRange(frame_rate(fps));
                let s = ticker.ivars();
                s.interval.set(1.0 / f64::from(fps));
                s.snow.borrow_mut().set_fps(fps);
            }
        });
    });
}

/// Always clear both paths on the first frame without a vehicle.
fn apply_plow(scene: &Scene, snow: &mut Snow, pass: Option<effects_core::plow::Frame>) {
    scene.set_plow(pass.map(|f| f.pose));
    let on_dock = pass.is_some_and(|f| f.on_dock);
    snow.set_plow(pass.and_then(|f| f.sweep), on_dock);
    snow.set_tire(pass.and_then(|f| f.tire), on_dock);
}

#[cfg(test)]
mod plow_exit;
#[cfg(test)]
mod plow_pass;
#[cfg(test)]
mod tire_tests;

/// Only the render thread writes this flag, and only on a start, stop or display change.
static PLOW_RUNNING: AtomicBool = AtomicBool::new(false);

pub(crate) fn plow_running() -> bool {
    PLOW_RUNNING.load(Relaxed)
}

fn update_plow_status() {
    let running =
        LINKS.with_borrow(|links| links.iter().any(|(_, t)| t.ivars().plow.borrow().running()));
    if PLOW_RUNNING.swap(running, Relaxed) != running {
        DispatchQueue::main().exec_async(crate::control::plow_changed);
    }
}

pub(crate) fn run_snowplow() {
    on_render_thread(|| {
        if plow_running() {
            return;
        }
        LINKS.with_borrow(|links| {
            for (_, ticker) in links {
                let s = ticker.ivars();
                if !s.paused.load(Relaxed) {
                    let size = s.snow.borrow().params().screen.map(f64::from);
                    let dock = *s.dock.lock().unwrap();
                    s.plow.borrow_mut().start(size, dock);
                }
            }
        });
        update_plow_status();
    });
}

/// Called on the render thread when this display's link stops.
pub(crate) fn stop_plow(gate: &Arc<AtomicBool>) {
    LINKS.with_borrow(|links| {
        for (_, ticker) in links {
            let s = ticker.ivars();
            if Arc::ptr_eq(gate, &s.paused) {
                s.plow.borrow_mut().cancel();
            }
        }
    });
    update_plow_status();
}

/// Use the same screen-local obstacles as rendering and hit testing. The frame that sees the
/// new ball settle saves it, just as it would after a throw.
pub(crate) fn add_snowball(key: String, x: f64) {
    on_render_thread(move || {
        let result = LINKS.with_borrow(|links| {
            let s = links
                .iter()
                .map(|(_, t)| t.ivars())
                .find(|s| s.key == key)
                .ok_or("Try again on a connected display.")?;
            if s.paused.load(Relaxed) {
                return Err("Wait for snow to resume on this display, then try again.");
            }
            let frame = s.frame.get();
            let (windows, _) = s.windows.lock().unwrap().on(&frame);
            let dock = *s.dock.lock().unwrap();
            crate::hit::desk(&key, [frame.width, frame.height], |desk, _| {
                desk.make_snowball(x, dock, &windows, REDUCE_MOTION.load(Relaxed))
            })
            .map_err(|error| match error {
                PlacementError::Full => "This display has reached its snowball limit.",
                PlacementError::NoRoom => {
                    "Make some space along the bottom of the screen and try again."
                }
            })
        });
        if let Err(reason) = result {
            DispatchQueue::main().exec_async(move || crate::hit::placement_failed(reason));
        }
    });
}

/// Runs `links` on the render thread from now on, for the screens at `frames`; links kept from
/// unchanged screens run on, the rest stop and their surfaces and buffers go with them.
fn run_links(links: Vec<Slot<Link>>, frames: &[Rect]) {
    let run_loop = NSRunLoop::currentRunLoop();
    for slot in &links {
        if let Slot::New((link, _)) = slot {
            unsafe { link.addToRunLoop_forMode(&run_loop, NSRunLoopCommonModes) };
        }
    }
    let (links, old) = Slot::assemble(LINKS.take(), links);
    for (i, ((_, ticker), frame)) in links.iter().zip(frames).enumerate() {
        ticker.ivars().screen.set(i);
        ticker.ivars().frame.set(*frame);
    }
    LINKS.set(links);
    update_plow_status();
    LEDGER.with(|l| l.take());
    for (link, _) in &old {
        link.invalidate();
    }
}

/// Replaces the display links, when the screens change.
pub(crate) fn replace(links: Vec<Slot<Link>>, frames: Vec<Rect>) {
    let links = AssertSend(Cell::new(Some((links, frames))));
    on_render_thread(move || {
        if let Some((links, frames)) = links.0.take() {
            run_links(links, &frames);
        }
    });
}

/// Runs `work` on the render thread between ticks.
pub(crate) fn on_render_thread(work: impl Fn() + 'static) {
    let run_loop = &RUN_LOOP.get().expect("render thread started").0;
    let block = RcBlock::new(work);
    unsafe { run_loop.perform_block(kCFRunLoopCommonModes.map(|m| m.as_ref()), Some(&block)) };
    run_loop.wake_up();
}

/// Runs the display links on a dedicated user-interactive thread, so waiting for the commit phase
/// or the GPU never blocks the main thread.
pub(crate) fn spawn(links: Vec<Slot<Link>>, frames: Vec<Rect>) {
    let links = AssertSend((links, frames));
    let (started, ready) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (links, frames) = { links }.0;
        name_thread(c"render");
        let current = CFRunLoop::current().expect("run loop");
        RUN_LOOP.get_or_init(|| AssertSend(current));
        started.send(()).unwrap();
        unsafe {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
        }
        run_links(links, &frames);
        NSRunLoop::currentRunLoop().run();
    });
    ready.recv().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resized_tree_can_be_picked_up_after_a_free_drop_and_clears_the_menu_bar() {
        let mut desk = Desk::new(1512., 982., &[]);
        let dock = Some(Rect::new(126., 897., 1260., 85.));
        let step = |desk: &mut Desk, scale| {
            desk.set_tree(true, true);
            desk.set_tree_layout(scale, 38.);
            desk.step_on_desktop(1. / 30., dock, &[]);
            desk.tree_base().unwrap()
        };
        let [x, y] = step(&mut desk, 1.);
        assert!(desk.grab([x, y - 9.], 0.));
        desk.drag([600., 411.], 0.5);
        assert_eq!(step(&mut desk, 1.), [600., 420.]);
        desk.release(0.6);
        let branch = [663., 353.];
        assert_eq!(step(&mut desk, 0.6), [600., 420.]);
        assert_eq!(hit_region(&desk, branch, &[], dock), None);
        assert_eq!(step(&mut desk, 1.5), [600., 420.]);
        let area = hit_region(&desk, branch, &[], dock).unwrap();
        assert!(area.contains(branch));
        let cover = effects_core::Window {
            id: 1,
            frame: area,
            seen: 1.,
        };
        assert_eq!(hit_region(&desk, branch, &[cover], dock), None);
        assert!(desk.grab(branch, 1.));
        desk.drag([0., 0.], 1.5);
        desk.release(1.6);
        let [left, bottom] = step(&mut desk, 1.5);
        assert_eq!([left, bottom], [65. * 1.5, 38. + 219. * 1.5]);
        assert!(hit_region(&desk, [left, bottom - 12.], &[], dock).is_some());
    }

    #[test]
    fn a_visible_ball_precedes_the_tree_and_both_yield_to_windows_and_the_dock() {
        let mut desk = Desk::new(800., 500., &[]);
        desk.set_tree(true, true);
        desk.step_on_desktop(1. / 30., None, &[]);
        let [x, base] = desk.tree_base().unwrap();
        let at = [x, base - effects_core::objects::NEW_RADIUS];
        let trunk = hit_region(&desk, at, &[], None).unwrap();
        assert_eq!(Some(trunk), desk.tree_hit(at));
        let cover = Rect::new(x - 50., base - 40., 100., 40.);
        let windows = [effects_core::Window {
            id: 1,
            frame: cover,
            seen: 0.0,
        }];
        assert_eq!(hit_region(&desk, at, &windows, None), None);
        assert_eq!(hit_region(&desk, at, &[], Some(cover)), None);
        assert!(desk.add(x));
        let front = hit_region(&desk, at, &[], None).unwrap();
        assert_ne!(front, trunk);
        assert!(front.contains(at));
        assert_eq!(hit_region(&desk, at, &windows, None), None);
        assert_eq!(hit_region(&desk, at, &[], Some(cover)), None);
        assert!(desk.grab(at, 1.0));
        desk.drag([x + 100., at[1]], 1.1);
        assert_eq!(hit_region(&desk, at, &[], None), None);
        assert_eq!(desk.tree_base(), Some([x, base]));
        desk.release(1.4);
        assert_eq!(hit_region(&desk, at, &[], None), Some(trunk));
    }

    #[test]
    fn hover_is_told_on_change_and_every_second_while_on_a_ball() {
        let ball = Rect::new(10.0, 10.0, 20.0, 20.0);
        let moved = Rect::new(11.0, 10.0, 20.0, 20.0);
        assert!(!hover_due(None, None, 5.0));
        assert!(hover_due(None, Some(ball), 5.0));
        assert!(!hover_due(Some((ball, 5.0)), Some(ball), 5.9));
        assert!(hover_due(Some((ball, 5.0)), Some(ball), 6.1));
        assert!(hover_due(Some((ball, 5.0)), Some(moved), 5.1));
        assert!(hover_due(Some((ball, 5.0)), None, 5.1));
    }
}
