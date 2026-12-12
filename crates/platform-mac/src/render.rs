//! Frames are made on a dedicated thread, from one display link per screen, and committed a fixed
//! time after vsync: a commit right at vsync races the compositor, which starts ~0.5 ms later, and
//! lands frames a refresh early or late.

use std::cell::{Cell, RefCell};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::DispatchQueue;

use effects_core::screens::Slot;
use effects_core::{DENSITIES, Rect, WINDS, Window};
use effects_render::Snow;
use effects_render::piles::Ledger;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::{CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::CGEvent;
use objc2_foundation::{NSObject, NSRunLoop, NSRunLoopCommonModes};
use objc2_metal::MTLCommandQueue;
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink};

use crate::control::{CLEAN, DENSITY, WIND};

/// Mirrors the system's Reduce Motion setting; the main thread keeps it current.
pub(crate) static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);
use crate::overlay::Target;
use crate::snow::{Buffer, Scene};
use crate::stats::{CHECK_SURFACE, COUNTERS, SURFACE_CHECK, name_thread};
use crate::windows::Windows;

pub(crate) struct ScreenRender {
    pub queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pub target: Target,
    pub scene: Scene,
    pub snow: RefCell<Snow>,
    /// This screen's place in `NSScreen::screens`; it changes when the screens do.
    pub screen: Cell<usize>,
    pub key: String,
    /// The square of the ball under the pointer as last told to the main thread, and when.
    pub hover: Cell<Option<(Rect, f64)>>,
    /// Indices into `DENSITIES` and `WINDS` that `snow` uses.
    pub density: Cell<usize>,
    pub wind: Cell<usize>,
    pub reduce_motion: Cell<bool>,
    pub windows: Windows,
    /// The Dock on this screen, in its coordinates; the main thread keeps it current.
    pub dock: Arc<Mutex<Option<Rect>>>,
    /// This screen in window list coordinates.
    pub frame: Cell<Rect>,
    /// Seconds after vsync at which a frame is committed.
    pub phase: f64,
    /// Target seconds between frames.
    pub interval: f64,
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
        let wait = vsync + s.phase - CACurrentMediaTime();
        if wait > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
        if s.paused.load(Relaxed) {
            COUNTERS.paused_ticks.fetch_add(1, Relaxed);
            return;
        }
        let (screen, frame) = (s.screen.get(), s.frame.get());
        let drawn = s.target.present(|texture| {
            let snapshot = s.windows.lock().unwrap();
            let relative = |w: &Window| Window {
                frame: w.frame.relative_to(&frame),
                ..*w
            };
            let (windows, held) = snapshot.on(&frame);
            let trail: Vec<Window> = snapshot.trail.iter().map(relative).collect();
            let mut snow = s.snow.borrow_mut();
            // Only with more than one screen may a pile change screen.
            let shared = LINKS.with(|l| l.borrow().len() > 1);
            let incoming = if shared {
                let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
                LEDGER.with(|l| l.borrow().before(screen, &mut snow, &ids))
            } else {
                Vec::new()
            };
            for &id in &snapshot.minimised {
                snow.spill(id);
            }
            let dock = *s.dock.lock().unwrap();
            snow.set_dock(dock);
            let pointer = CGEvent::new(None).map(|event| {
                let at = CGEvent::location(Some(&event));
                [at.x - frame.x, at.y - frame.y]
            });
            let now = CACurrentMediaTime();
            let size = snow.params().screen.map(f64::from);
            let dt = f64::from(snow.params().dt);
            let (holding, under, settled) = crate::hit::desk(&s.key, size, |desk| {
                desk.gain(effects_render::scooped_area(s.scene.scooped()));
                let settled = desk.step(dt);
                let scoop = desk.take_scoop();
                snow.set_objects(desk.balls(), scoop);
                let under = pointer.and_then(|p| desk.ball_at(p));
                (desk.holding(), under, settled)
            });
            match pointer {
                Some(_) if holding => snow.hide_pointer(),
                Some(at) => snow.set_pointer(now, at),
                None => {}
            }
            // A ball behind a window or the Dock is not under the pointer.
            let covered = |at: [f64; 2]| {
                let inside = |r: &Rect| {
                    at[0] >= r.x && at[0] < r.x + r.width && at[1] >= r.y && at[1] < r.y + r.height
                };
                windows.iter().any(|w| inside(&w.frame)) || dock.as_ref().is_some_and(inside)
            };
            let ball = under
                .filter(|_| !holding && !pointer.is_some_and(covered))
                .map(|b| {
                    Rect::new(
                        b.x - b.r - 2.0,
                        b.y - b.r - 2.0,
                        2.0 * b.r + 4.0,
                        2.0 * b.r + 4.0,
                    )
                });
            tell_hover(s, ball, frame, now);
            if settled {
                DispatchQueue::main().exec_async(crate::hit::save);
            }
            snow.track(&trail);
            let params = *snow.step(&windows, &held);
            drop(snapshot);
            let copies = Ledger::copies(&incoming, &snow);
            s.scene.render(&s.queue, texture, &params, &copies);
            if shared {
                let now = CACurrentMediaTime();
                LEDGER.with(|l| l.borrow_mut().after(screen, &snow, s.scene.piles(), now));
            }
        });
        if !drawn {
            COUNTERS.skipped.fetch_add(1, Relaxed);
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
            if now - last >= 1.5 * s.interval - 0.001 {
                COUNTERS.late.fetch_add(1, Relaxed);
            }
        }
    }
}

fn tell_hover(s: &ScreenRender, ball: Option<Rect>, screen: Rect, now: f64) {
    if hover_due(s.hover.get(), ball, now) {
        s.hover.set(ball.map(|b| (b, now)));
        let key = s.key.clone();
        DispatchQueue::main().exec_async(move || crate::hit::hover(key, screen, ball));
    }
}

/// When the ball under the pointer changes, and again every second while there is one: a screen
/// stopped in between hid the panel.
fn hover_due(last: Option<(Rect, f64)>, ball: Option<Rect>, now: f64) -> bool {
    match (last, ball) {
        (None, None) => false,
        (Some((was, at)), Some(ball)) => was != ball || now - at > 1.0,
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
