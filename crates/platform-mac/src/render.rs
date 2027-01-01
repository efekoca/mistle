//! Frames are made on a dedicated thread, from one display link per screen, and committed a fixed
//! time after vsync: a commit right at vsync races the compositor, which starts ~0.5 ms later, and
//! lands frames a refresh early or late.

use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use block2::RcBlock;
use dispatch2::DispatchQueue;

use effects_core::cat::CatTiming;
use effects_core::objects::{Desk, PlacementError};
use effects_core::panel::Action;
pub(crate) use effects_core::panel::Event;
use effects_core::screens::{Slot, Snapshot};
use effects_core::visit::{Arrival, Plan, Visit};
use effects_core::weather::{RestingWind, Weather};
#[cfg(test)]
use effects_core::{DENSITIES, WINDS};
use effects_core::{FlakeMode, FlakeSize, ObjectLayer, Rect, Window, tr};
use effects_render::cat::HourCache;
#[cfg(test)]
use effects_render::faded_at;
use effects_render::piles::Ledger;
use effects_render::{Snow, cat, object_windows};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::{CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::CGEvent;
use objc2_foundation::{NSObject, NSPort, NSRunLoop, NSRunLoopCommonModes};
use objc2_metal::MTLCommandQueue;
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink, CAFrameRateRange};

use crate::control::{CLEAN, HELD_WIND, RESTING_WIND, WEATHER, WINDOW_SNOW};
use crate::hit::Area;
use crate::overlay::Target;
use crate::snow::{Buffer, Scene};
use crate::stats::{CHECK_SURFACE, COUNTERS, SURFACE_CHECK, name_thread};
use crate::windows::Windows;

pub(crate) mod hesper;

pub(crate) static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);
pub(crate) static POWER_SCALE: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
/// Whether the power state lets Hesper come unasked.
pub(crate) static SURPRISES: AtomicBool = AtomicBool::new(true);
pub(crate) const FULL_WIND: u32 = 1.0_f32.to_bits();

static RESTING: Mutex<RestingWind> = Mutex::new(RestingWind::new());
static SHARE: AtomicU32 = AtomicU32::new(FULL_WIND);
/// `CACurrentMediaTime` of the next refresh of `SHARE`, as `f64` bits.
static SHARE_DUE: AtomicU64 = AtomicU64::new(0);

/// The resting share of the chosen wind. Whichever screen first finds it due refreshes it, about
/// twice a minute; the curve is far slower than that.
fn wind_share(now: f64) -> u32 {
    if !RESTING_WIND.load(Relaxed) {
        return HELD_WIND.load(Relaxed);
    }
    let due = SHARE_DUE.load(Relaxed);
    if now >= f64::from_bits(due)
        && SHARE_DUE
            .compare_exchange(due, (now + 30.0).to_bits(), Relaxed, Relaxed)
            .is_ok()
    {
        let held = REDUCE_MOTION.load(Relaxed) || f32::from_bits(POWER_SCALE.load(Relaxed)) < 1.0;
        let share = RESTING
            .lock()
            .unwrap()
            .update(now, local_minutes(SystemTime::now()), held);
        SHARE.store((share as f32).to_bits(), Relaxed);
    }
    SHARE.load(Relaxed)
}

/// What falls and blows at `now`, seconds of `CACurrentMediaTime`.
pub(crate) fn weather(now: f64) -> Weather {
    let share = f32::from_bits(wind_share(now));
    WEATHER.lock().unwrap().at(now, share)
}

/// The share of the wind on screen now, for Keep Steady.
pub(crate) fn shown_share() -> f32 {
    f32::from_bits(wind_share(CACurrentMediaTime()))
}

/// Local wall-clock minutes since the epoch.
pub(crate) fn local_minutes(time: SystemTime) -> f64 {
    let now = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as libc::time_t;
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    unsafe { libc::localtime_r(&now, &mut tm) };
    (now + tm.tm_gmtoff) as f64 / 60.0
}

/// Local wall-clock hour (0..24), derived from `local_minutes`.
fn local_hour_of(time: SystemTime) -> u8 {
    local_minutes(time).div_euclid(60.0).rem_euclid(24.0) as u8
}

fn cat_local_hour(now: f64) -> u8 {
    CAT_HOUR.with_borrow_mut(|cache| cache.hour(now, || local_hour_of(SystemTime::now())))
}

pub(crate) struct ScreenRender {
    pub queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pub target: Target,
    pub ambient: RefCell<Option<crate::ambient::Frame>>,
    pub scene: Scene,
    pub snow: RefCell<Snow>,
    pub plow: RefCell<effects_core::plow::Plow>,
    pub visit: RefCell<Visit>,
    /// This screen's place in `NSScreen::screens`; it changes when the screens do.
    pub screen: Cell<usize>,
    pub key: Arc<str>,
    /// The hit region under the pointer as last told to the main thread, and when.
    pub hover: Cell<Option<(Area, f64)>>,
    pub previous_pointer: Cell<Option<[f64; 2]>>,
    /// The weather `snow` uses.
    pub weather: Cell<Weather>,
    pub reduce_motion: Cell<bool>,
    pub power_scale: Cell<f32>,
    pub windows: Windows,
    pub local: RefCell<Snapshot>,
    /// The Dock on this screen, in its coordinates; the main thread keeps it current.
    pub dock: Arc<Mutex<Option<Rect>>>,
    /// This screen in window list coordinates.
    pub frame: Cell<Rect>,
    /// Screen-local perchable work area (top menu bar / notch and side Docks reserved).
    pub work_area: Cell<Rect>,
    /// Seconds after vsync at which a frame is committed.
    pub phase: Cell<f64>,
    pub refresh: Cell<f32>,
    pub following: Cell<bool>,
    /// Target seconds between frames.
    pub interval: Cell<f64>,
    pub last_commit: Cell<f64>,
    /// Set while the screen is paused: nothing may be drawn or committed.
    pub paused: Arc<AtomicBool>,
    /// Set as soon as a fade out starts, cleared only after settling.
    pub pausing: Arc<AtomicBool>,
    /// False only when the user turned snow off on this display.
    pub enabled: Arc<AtomicBool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DWRenderTicker"]
    #[ivars = ScreenRender]
    pub(crate) struct Ticker;

    impl Ticker {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            let s = self.ivars();
            let was = s.following.get();
            let vsync = link.timestamp();
            if was && s.interval.get() < 1. / f64::from(crate::control::FPS.load(Relaxed)) {
                // ProMotion can deliver less than the requested refresh.
                let dt = link.targetTimestamp() - vsync;
                if (0.001..=0.1).contains(&dt) {
                    s.snow.borrow_mut().set_fps((1. / dt) as f32);
                }
            }
            self.frame(vsync);
            if was || s.following.get() {
                s.update_rate(link, crate::control::FPS.load(Relaxed) as f32);
            }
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
        let weather = weather(vsync);
        if s.weather.replace(weather) != weather {
            s.snow.borrow_mut().follow(&weather);
        }
        s.snow.borrow_mut().set_clean_windows(CLEAN.load(Relaxed));
        s.snow
            .borrow_mut()
            .set_window_snow(WINDOW_SNOW.load(Relaxed));
        let reduce = REDUCE_MOTION.load(Relaxed);
        if s.reduce_motion.replace(reduce) != reduce {
            s.snow.borrow_mut().set_reduce_motion(reduce);
        }
        let scale = f32::from_bits(POWER_SCALE.load(Relaxed));
        if s.power_scale.replace(scale) != scale {
            s.snow.borrow_mut().ease_power_scale(scale);
        }
        let wait = vsync + s.phase.get() - CACurrentMediaTime();
        if wait > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
        if s.paused.load(Relaxed) {
            COUNTERS.paused_ticks.fetch_add(1, Relaxed);
            return;
        }
        let (screen, frame) = (s.screen.get(), s.frame.get());
        let was_ready = s.target.available();
        let drawn = s.target.present_if(|texture| {
            let mut local = s.local.borrow_mut();
            let (cat_enabled, coat) = crate::control::cat_settings();
            let idle = {
                let list = s.windows.lock().unwrap();
                list.snapshot.project(&frame, &mut local);
                if cat_enabled {
                    list.cat_idle(crate::windows::polling(), std::time::Instant::now())
                } else {
                    None
                }
            };
            let Snapshot {
                windows,
                panels,
                held,
                minimised,
                trail,
            } = &mut *local;
            let dock = *s.dock.lock().unwrap();
            let active = || !s.paused.load(Relaxed);
            let mut snow = s.snow.borrow_mut();
            let wake = || {
                let copies = LEDGER.with_borrow(|l| l.retry(screen, &mut snow));
                (*snow.params(), copies)
            };
            if !active() || !s.scene.resume(&s.queue, active, wake) {
                return false;
            }
            if let Some((peaks, generation)) = s.scene.try_peaks() {
                snow.apply_peaks(&peaks, generation);
            }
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
            let dock = snow.dock_towards(dock);
            crate::dock::set_snow_dock(&mut snow, dock);
            snow.set_panels(panels);
            let pointer = CGEvent::new(None).map(|event| {
                let at = CGEvent::location(Some(&event));
                [at.x - frame.x, at.y - frame.y]
            });
            let now = CACurrentMediaTime();
            let size = snow.params().screen.map(f64::from);
            let dt = f64::from(snow.params().dt);
            let automatic =
                crate::control::PLOW_AUTO.load(Relaxed) && scale >= 1.0 && !s.pausing.load(Relaxed);
            if event() == Event::Hesper {
                // Only the chosen display walks. Hold the automatic plow
                // clock on every display until the visit has finished.
                s.plow.borrow_mut().hold(automatic, reduce);
                let mut visit = s.visit.borrow_mut();
                if let Some(at) = pointer {
                    visit.watch(at);
                }
                if !visit.running() {
                    s.scene.transition(&snow, None);
                } else if !advance_visit(&s.scene, &mut snow, &mut visit, dock, reduce) {
                    drop(visit);
                    update_event_status();
                }
            } else {
                let mut plow = s.plow.borrow_mut();
                let was_running = plow.running();
                // Without falling snow the next automatic run waits where it was.
                let pass = if was_running || snow.falling() > 0 {
                    plow.step(dt, size, dock, automatic, reduce)
                } else {
                    plow.hold(automatic, reduce);
                    None
                };
                drop(plow);
                if was_running != pass.is_some() {
                    update_event_status();
                }
                apply_plow(&s.scene, &mut snow, pass);
            }
            if cat_enabled {
                s.update_cat(&snow, dock, coat, now);
            }
            if let Some(at) = pointer.filter(|_| !s.pausing.load(Relaxed)) {
                snow.set_pointer(now, at);
            } else {
                snow.hide_pointer();
            }
            let (tree, base, tree_scale, layer) =
                crate::hit::desk(&s.key, size, |desk, tree, layer, style| {
                    desk.set_cozy_box(
                        cat_enabled && crate::control::COZY_BOX.load(Relaxed) && s.scene.has_cat(),
                    );
                    snow.set_snowman_style(style);
                    let changed = s.scene.with_cat(|resident| {
                        let visit = s.visit.borrow();
                        let plow = s.plow.borrow();
                        let play = resident.and_then(|cat| {
                            if !cat_enabled || s.pausing.load(Relaxed) {
                                cat.freeze(desk);
                                return None;
                            }
                            cat.limit_window_perches(s.work_area.get(), panels);
                            cat.set_purr(crate::control::CAT_PURR.load(Relaxed));
                            cat.set_size(crate::control::cat_size());
                            Some(cat::Play {
                                cat,
                                idle,
                                visit: &visit,
                                plow: &plow,
                            })
                        });
                        snow.step_objects_with_cat(
                            desk,
                            layer,
                            windows,
                            now,
                            s.scene.try_scooped(),
                            play,
                        )
                    });
                    if changed {
                        let formed = desk
                            .take_new_snowman()
                            .map(|balls| (SystemTime::now(), balls));
                        DispatchQueue::main().exec_async(move || {
                            crate::hit::save();
                            crate::control::snowballs_changed();
                            if let Some((at, balls)) = formed {
                                crate::control::offer_memory(at, balls, style, &weather);
                            }
                        });
                    }
                    let inside = s.scene.cat_in_box();
                    let front = desk.cozy_box_front(layer, inside);
                    s.scene
                        .set_cozy_box(desk.cozy_box_base(), desk.cat_size(), inside, front);
                    s.scene.set_snowmen(desk.snowman_heads(), style);
                    (tree, desk.tree_base(), desk.tree_scale(), layer)
                });
            s.scene.set_tree(tree, base, tree_scale, now, reduce);
            snow.step_tracked(windows, held, trail.make_contiguous());
            s.scene.set_shatter(snow.shatter_frame());
            s.scene.set_heap_generation(snow.heap_generation());
            s.scene.sync_cat_window(&snow);
            let copies = Ledger::copies(&incoming, &snow);
            if !s
                .scene
                .render_while(&s.queue, texture, snow.params(), &copies, active)
            {
                return false;
            }
            let cat_target = if cat_enabled && !s.pausing.load(Relaxed) {
                s.scene
                    .cat_hit_target(&snow, windows, &s.visit.borrow(), &s.plow.borrow())
            } else {
                None
            };
            let under = crate::hit::desk(&s.key, size, |desk, _, _, _| {
                desk.set_cat(cat_target);
                desk.set_unseen(s.scene.unseen());
                s.following
                    .set(!s.pausing.load(Relaxed) && desk.following_hand());
                let previous = s.previous_pointer.replace(pointer);
                desktop_hover(desk, pointer?, previous, windows, dock, layer, &snow)
            });
            tell_hover(s, under, frame, now);
            if shared {
                let now = CACurrentMediaTime();
                LEDGER.with(|l| l.borrow_mut().after(screen, &snow, s.scene.piles(), now));
            }
            active()
        });
        if s.target.available() && !was_ready {
            DispatchQueue::main().exec_async(crate::control::event_changed);
        }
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
        if let Some(sample) = s.scene.cat_purr() {
            if s.can_start() && !s.scene.unseen().cat {
                crate::purr::OUTPUT.update::<crate::purr::Mac>(sample);
            } else {
                crate::purr::OUTPUT.stop();
            }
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

fn desktop_hover(
    desk: &Desk,
    at: [f64; 2],
    previous: Option<[f64; 2]>,
    windows: &[Window],
    dock: Option<Rect>,
    layer: ObjectLayer,
    snow: &Snow,
) -> Option<Area> {
    let hit = |at| snow.desktop_hover(desk, at, windows, dock, layer);
    let area = desk.prepare_hit(at, previous, dock, hit)?;
    Some(Area {
        rect: area.rect,
        kind: area.kind,
        front: layer == ObjectLayer::Front,
    })
}

fn tell_hover(s: &ScreenRender, area: Option<Area>, screen: Rect, now: f64) {
    if hover_due(s.hover.get(), area, now, crate::hit::hidden_at()) {
        s.hover.set(area.map(|b| (b, now)));
        let key = s.key.clone();
        let paused = s.paused.clone();
        let pausing = s.pausing.clone();
        DispatchQueue::main().exec_async(move || {
            if !paused.load(Relaxed) {
                let area = area.filter(|a| {
                    a.kind != crate::hit::HitKind::Cat
                        || !pausing.load(Relaxed) && crate::control::cat_settings().0
                });
                crate::hit::hover(key, screen, area);
            }
        });
    }
}

/// A click can hide the panel between frames without changing the object under the pointer.
fn hover_due(last: Option<(Area, f64)>, area: Option<Area>, now: f64, hidden_at: f64) -> bool {
    match (last, area) {
        (None, None) => false,
        (Some((was, at)), Some(area)) => was != area || at <= hidden_at || now - at > 1.0,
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
    static CAT_HOUR: RefCell<HourCache> = const { RefCell::new(HourCache::new()) };
}

pub(crate) fn frame_rate(fps: f32) -> CAFrameRateRange {
    CAFrameRateRange {
        minimum: fps,
        maximum: fps,
        preferred: fps,
    }
}

pub(crate) fn set_tree_gifts(gifts: effects_core::tree::TreeGifts) {
    for_each_scene(move |scene| scene.set_tree_gifts(gifts));
}

pub(crate) fn set_flakes(mode: FlakeMode, size: FlakeSize) {
    on_render_thread(move || {
        LINKS.with_borrow(|links| {
            for (_, ticker) in links {
                ticker.ivars().snow.borrow_mut().set_flakes(mode, size);
            }
        });
    });
}

impl ScreenRender {
    fn rate(&self, fps: f32, allowed: bool) -> f32 {
        if self.following.get()
            && allowed
            && !self.paused.load(Relaxed)
            && !self.pausing.load(Relaxed)
        {
            fps.max(self.refresh.get())
        } else {
            fps
        }
    }

    fn update_rate(&self, link: &CADisplayLink, fps: f32) {
        let next = self.rate(fps, SURPRISES.load(Relaxed));
        let interval = 1. / f64::from(next);
        if self.interval.replace(interval) != interval {
            link.setPreferredFrameRateRange(frame_rate(next));
            self.snow.borrow_mut().set_fps(next);
        }
    }
}

pub(crate) fn picked_up(key: Arc<str>) {
    on_render_thread(move || {
        LINKS.with_borrow(|links| {
            if let Some((link, t)) = links.iter().find(|(_, t)| t.ivars().key == key) {
                let s = t.ivars();
                let size = s.snow.borrow().params().screen.map(f64::from);
                s.following.set(crate::hit::desk(&key, size, |d, _, _, _| {
                    d.following_hand()
                }));
                s.update_rate(link, crate::control::FPS.load(Relaxed) as f32);
            }
        });
    });
}

pub(crate) fn set_fps(fps: f32) {
    on_render_thread(move || {
        LINKS.with_borrow(|links| {
            for (link, ticker) in links {
                ticker.ivars().update_rate(link, fps);
            }
        });
    });
}

fn apply_rates<'a>(
    targets: impl IntoIterator<Item = (&'a Cell<f64>, &'a Cell<f32>)>,
    rates: &[isize],
) {
    for (i, ((slot, refresh), &hz)) in targets.into_iter().zip(rates).enumerate() {
        refresh.set(hz as f32);
        let phase = crate::commit_phase(hz);
        if slot.replace(phase) != phase {
            crate::stats::event(format!("screen {i} commit phase +{} ms", phase * 1e3));
        }
    }
}

pub(crate) fn set_rates(rates: Vec<isize>) {
    on_render_thread(move || {
        LINKS.with_borrow(|links| {
            apply_rates(
                links
                    .iter()
                    .map(|(_, t)| (&t.ivars().phase, &t.ivars().refresh)),
                &rates,
            );
        });
    });
}

/// Always clear both paths on the first frame without a vehicle.
fn apply_plow(scene: &Scene, snow: &mut Snow, pass: Option<effects_core::plow::Frame>) {
    scene.transition(snow, pass.and_then(|f| f.stage));
    scene.set_plow(pass.map(|f| f.pose));
    snow.set_plow_frame(pass.as_ref());
}

fn advance_visit(
    scene: &Scene,
    snow: &mut Snow,
    visit: &mut Visit,
    dock: Option<Rect>,
    reduced: bool,
) -> bool {
    let p = snow.params();
    let frame = visit.step(p.dt.into(), p.screen.map(f64::from), dock, reduced);
    snow.set_visit(frame.as_ref());
    scene.transition(snow, visit.stage());
    if let Some(frame) = frame {
        scene.set_visitor(Some(frame.pose), frame.anchor, frame.clip);
        scene.set_visitor_opacity(visit.opacity(&frame));
    } else {
        scene.set_visitor(None, [0.; 2], [0.; 2]);
    }
    visit.running()
}

#[cfg(test)]
mod plow_exit;
#[cfg(test)]
mod plow_pass;
#[cfg(test)]
mod snowman_pass;
#[cfg(test)]
mod tire_tests;
#[cfg(test)]
mod visitor_pass;

/// One snapshot for the menu and Home. Only the render thread writes it.
static EVENT: AtomicU8 = AtomicU8::new(Event::Idle as u8);

pub(crate) fn event() -> Event {
    match EVENT.load(Relaxed) {
        x if x == Event::Plow as u8 => Event::Plow,
        x if x == Event::Hesper as u8 => Event::Hesper,
        _ => Event::Idle,
    }
}

pub(crate) fn remove_cat() {
    for_each_scene(Scene::remove_cat);
}

pub(crate) fn remove_cozy_box() {
    for_each_scene(|scene| scene.set_cozy_box(None, 1., false, false));
}

fn for_each_scene(f: impl Fn(&Scene) + 'static) {
    // Nothing is drawn before the render thread starts.
    if RUN_LOOP.get().is_none() {
        return;
    }
    on_render_thread(move || {
        LINKS.with_borrow(|links| {
            for (_, t) in links {
                f(&t.ivars().scene);
            }
        });
    });
}

pub(crate) fn prune_cat() {
    on_render_thread(|| {
        LINKS.with_borrow(|links| {
            for (_, t) in links {
                let s = t.ivars();
                if !s.enabled.load(Relaxed) {
                    s.scene.remove_cat();
                }
            }
        });
    });
}

impl ScreenRender {
    fn update_cat(&self, snow: &Snow, dock: Option<Rect>, coat: effects_core::CatCoat, now: f64) {
        LINKS.with_borrow(|links| {
            self.update_cat_in_at(
                links.iter().map(|(_, t)| t.ivars()),
                snow,
                dock,
                coat,
                Some(now),
            );
        });
    }

    #[cfg(test)]
    fn update_cat_in<'a>(
        &self,
        screens: impl Iterator<Item = &'a ScreenRender> + Clone,
        snow: &Snow,
        dock: Option<Rect>,
        coat: effects_core::CatCoat,
    ) {
        self.update_cat_in_at(screens, snow, dock, coat, None);
    }

    fn update_cat_in_at<'a>(
        &self,
        screens: impl Iterator<Item = &'a ScreenRender> + Clone,
        snow: &Snow,
        dock: Option<Rect>,
        coat: effects_core::CatCoat,
        now: Option<f64>,
    ) {
        let current = screens.clone().position(|s| s.scene.has_cat());
        let owner = cat::display(
            current,
            screens.clone().map(|s| {
                let shelf = if s.screen.get() == self.screen.get() {
                    dock
                } else {
                    *s.dock.lock().unwrap()
                };
                cat::Display {
                    floor: s.frame.get().height,
                    dock: shelf,
                    enabled: s.enabled.load(Relaxed) && s.target.available(),
                }
            }),
        );
        for (i, s) in screens.enumerate() {
            match cat::action(owner == Some(i), s.pausing.load(Relaxed)) {
                cat::Action::Remove => s.scene.remove_cat(),
                cat::Action::Advance if s.screen.get() == self.screen.get() => {
                    let hour = now.map(cat_local_hour);
                    s.scene.update_cat(
                        coat,
                        || {
                            cat::Cat::sized(
                                CACurrentMediaTime().to_bits(),
                                snow,
                                CatTiming::default(),
                                crate::control::cat_size(),
                            )
                            .arriving(snow)
                        },
                        |cat| {
                            if let Some(hour) = hour {
                                cat.set_local_hour(hour);
                            }
                        },
                    );
                }
                _ => {}
            }
        }
    }

    fn running(&self) -> Option<Event> {
        if self.plow.borrow().running() {
            Some(Event::Plow)
        } else if self.visit.borrow().running() {
            Some(Event::Hesper)
        } else {
            None
        }
    }

    fn cancel_events(&self) {
        self.plow.borrow_mut().cancel();
        self.visit.borrow_mut().cancel();
        let mut snow = self.snow.borrow_mut();
        apply_plow(&self.scene, &mut snow, None);
        self.scene.clear_transition();
        snow.set_visit(None);
        self.scene.set_visitor(None, [0.; 2], [0.; 2]);
    }
}

fn update_event_status() {
    let now = LINKS.with_borrow(|links| {
        links
            .iter()
            .find_map(|(_, t)| t.ivars().running())
            .unwrap_or(Event::Idle)
    });
    if now == Event::Idle {
        COVERED.store(false, Relaxed);
    }
    let previous = EVENT.swap(now as u8, Relaxed);
    if previous != now as u8 {
        if previous == Event::Plow as u8 {
            crate::hit::finish_plow();
        }
        DispatchQueue::main().exec_async(crate::control::event_changed);
    }
}

pub(crate) fn start_event(request: Event, from: Option<effects_core::ipc::server::Client>) {
    request_event(request, from, None);
}

fn request_event(
    request: Event,
    from: Option<effects_core::ipc::server::Client>,
    surprise: Option<hesper::Opportunity>,
) {
    on_render_thread(move || {
        if surprise.as_ref().is_some_and(|offer| !offer.current()) {
            return;
        }
        let result = LINKS.with_borrow(|links| {
            try_start_event(
                request,
                links.iter().map(|(_, t)| t.ivars()),
                surprise.as_ref(),
            )
        });
        match result {
            Ok(true) => {
                if request == Event::Hesper {
                    hesper::started();
                }
                update_event_status();
            }
            Err(reason) if surprise.is_none() => DispatchQueue::main()
                .exec_async(move || crate::control::event_failed(from, request, reason)),
            _ => {}
        }
    });
}

impl ScreenRender {
    fn can_start(&self) -> bool {
        self.target.available() && crate::pause::can_start_event(&self.paused, &self.pausing)
    }

    fn visit_windows(&self, automatic: bool) -> Option<Vec<Window>> {
        let state = self.windows.lock().unwrap();
        if automatic && !state.fresh(crate::windows::polling(), std::time::Instant::now()) {
            return None;
        }
        Some(state.snapshot.on(&self.frame.get()).0)
    }

    fn clear_path(&self) -> bool {
        let size = self.snow.borrow().params().screen.map(f64::from);
        let dock = *self.dock.lock().unwrap();
        self.visit_windows(true)
            .is_some_and(|windows| self.visit.borrow().clear_path(size, dock, &windows))
    }
}

fn try_start_event<'a>(
    request: Event,
    screens: impl Iterator<Item = &'a ScreenRender> + Clone,
    surprise: Option<&hesper::Opportunity>,
) -> Result<bool, &'static str> {
    let current = screens
        .clone()
        .find_map(ScreenRender::running)
        .unwrap_or(Event::Idle);
    if !current.admits(request)? {
        return Ok(false);
    }
    let mut eligible = false;
    let mut started = false;
    let mut best: Option<(&ScreenRender, Plan)> = None;
    for s in screens.filter(|s| s.can_start()) {
        eligible = true;
        let size = s.snow.borrow().params().screen.map(f64::from);
        let dock = *s.dock.lock().unwrap();
        match request {
            Event::Hesper => {
                let Some(windows) = s.visit_windows(surprise.is_some()) else {
                    continue;
                };
                let arrival = surprise.map_or(Arrival::Invited, |offer| Arrival::Surprise {
                    preferred: offer.preferred.as_deref() == Some(&s.key),
                });
                let plan = crate::hit::desk(&s.key, size, |desk, _, layer, _| {
                    let plan = Plan::new(size, dock, &windows, Some((desk, layer)), arrival)?;
                    Some(if let Some(cat) = s.scene.cat_place() {
                        plan.meet(cat, &windows, dock)
                    } else {
                        plan
                    })
                });
                if let Some(plan) = plan
                    && best
                        .as_ref()
                        .is_none_or(|(_, other)| plan.priority() > other.priority())
                {
                    best = Some((s, plan));
                }
            }
            Event::Plow => {
                let mut plow = s.plow.borrow_mut();
                plow.start(size, dock);
                started |= plow.running();
            }
            Event::Idle => return Ok(false),
        }
    }
    if let Some((s, plan)) = best
        && s.can_start()
        && surprise.is_none_or(|offer| offer.current() && s.visit_windows(true).is_some())
    {
        s.visit.replace(plan.start());
        COVERED.store(s.visit.borrow().covered(), Relaxed);
        return Ok(true);
    }
    if started {
        Ok(true)
    } else if !eligible {
        Err(tr("Wait for snow to resume on a display, then try again."))
    } else if request == Event::Hesper {
        Err(tr(
            "Hesper needs a little more space on the Dock or along the bottom of the screen.",
        ))
    } else {
        Err(tr("The snowplow needs a wider stretch of snow."))
    }
}

pub(crate) fn end_visit() {
    on_render_thread(|| {
        LINKS.with_borrow(|links| {
            for (_, t) in links {
                let s = t.ivars();
                if s.visit.borrow().running() {
                    if s.can_start() {
                        s.visit.borrow_mut().end();
                    } else {
                        s.cancel_events();
                    }
                }
            }
        });
        update_event_status();
    });
}

/// A newly obstructed surprise must not cross in front of an application.
pub(crate) fn check_visit_path() {
    if event() != Event::Hesper {
        return;
    }
    on_render_thread(|| {
        LINKS.with_borrow(|links| {
            for (_, t) in links {
                let s = t.ivars();
                if s.visit.borrow().guarded() && !s.clear_path() {
                    if s.can_start() {
                        s.visit.borrow_mut().end();
                    } else {
                        s.cancel_events();
                    }
                }
            }
        });
        update_event_status();
    });
}

static COVERED: AtomicBool = AtomicBool::new(false);

/// A surprise is walking in front of windows.
pub(crate) fn covered_visit() -> bool {
    COVERED.load(Relaxed)
}

/// A surprise in front of windows leaves when the user types, clicks or scrolls.
pub(crate) fn notice_return() {
    on_render_thread(|| {
        LINKS.with_borrow(|links| {
            for (_, t) in links {
                let mut visit = t.ivars().visit.borrow_mut();
                if visit.covered() {
                    visit.end();
                }
            }
        });
    });
}

impl ScreenRender {
    pub(crate) fn stop(&self, concealed: bool) {
        self.snow.borrow_mut().hide_pointer();
        self.previous_pointer.set(None);
        if self.scene.has_cat() {
            crate::purr::OUTPUT.stop();
            let size = self.snow.borrow().params().screen.map(f64::from);
            crate::hit::desk(&self.key, size, |desk, _, _, _| {
                self.scene.with_cat(|resident| {
                    if let Some(cat) = resident {
                        cat.freeze(desk);
                    }
                });
            });
        }
        if !concealed {
            self.scene.notify_cat_snowfall_stopped();
        }
        if !concealed || self.visit.borrow().automatic() {
            self.cancel_events();
        }
    }
}

/// Called on the render thread when this display's link stops.
pub(crate) fn stop_events(gate: &Arc<AtomicBool>, concealed: bool) {
    LINKS.with_borrow(|links| {
        for (link, ticker) in links {
            let s = ticker.ivars();
            if Arc::ptr_eq(gate, &s.paused) {
                s.following.set(false);
                s.update_rate(link, crate::control::FPS.load(Relaxed) as f32);
                s.stop(concealed);
            }
        }
    });
    update_event_status();
}

fn snowball_action(
    key: String,
    from: Option<effects_core::ipc::server::Client>,
    save_now: bool,
    action: impl FnOnce(&mut Desk, Option<Rect>, &[Window], bool) -> Result<(), &'static str>
    + Send
    + 'static,
) {
    let action = Cell::new(Some(action));
    on_render_thread(move || {
        let Some(action) = action.take() else {
            return;
        };
        let result = LINKS.with_borrow(|links| {
            let s = links
                .iter()
                .map(|(_, t)| t.ivars())
                .find(|s| s.key.as_ref() == key)
                .ok_or(tr("Try again on a connected display."))?;
            if s.paused.load(Relaxed) || !s.target.available() {
                return Err(tr(
                    "Wait for snow to resume on this display, then try again.",
                ));
            }
            let frame = s.frame.get();
            let (windows, _) = s.windows.lock().unwrap().snapshot.on(&frame);
            let dock = *s.dock.lock().unwrap();
            let reduce = REDUCE_MOTION.load(Relaxed);
            let weather = s.weather.get();
            crate::hit::desk(
                &key,
                [frame.width, frame.height],
                |desk, _, layer, style| {
                    desk.set_reduce_motion(reduce);
                    action(desk, dock, object_windows(layer, &windows), reduce)?;
                    if save_now {
                        desk.take_saved();
                    }
                    // A snowman built from the keyboard is as much the user's as a dropped one.
                    let formed = desk
                        .take_new_snowman()
                        .map(|balls| (SystemTime::now(), balls, style, weather));
                    Ok(formed)
                },
            )
        });
        match result {
            Ok(formed) => {
                hesper::toy(&key);
                DispatchQueue::main().exec_async(move || {
                    if save_now {
                        crate::hit::save();
                    }
                    crate::control::snowballs_changed();
                    if let Some((at, balls, style, weather)) = formed {
                        crate::control::offer_memory(at, balls, style, &weather);
                    }
                });
            }
            Err(reason) => DispatchQueue::main().exec_async(move || {
                if from.is_some() {
                    crate::control::send_error(from, reason);
                } else {
                    crate::menu::refused(Action::Make, reason);
                }
            }),
        }
    });
}

/// Use the same screen-local obstacles as rendering and hit testing. The frame that sees the
/// new ball settle saves it, just as it would after a throw.
pub(crate) fn add_snowball(key: String, x: f64, from: Option<effects_core::ipc::server::Client>) {
    snowball_action(key, from, false, move |desk, dock, windows, reduce| {
        desk.make_snowball(x, dock, windows, reduce)
            .map_err(|error| match error {
                PlacementError::Full => tr("This display has reached its snowball limit."),
                PlacementError::NoRoom => {
                    tr("Make some space along the bottom of the screen and try again.")
                }
            })
    });
}

pub(crate) fn stack_snowballs(key: String, from: Option<effects_core::ipc::server::Client>) {
    snowball_action(key, from, true, |desk, dock, windows, _| {
        desk.stack_snowballs(dock, windows)
            .map_err(|error| error.message())
    });
}

pub(crate) fn separate_snowman(key: String, from: Option<effects_core::ipc::server::Client>) {
    snowball_action(key, from, true, |desk, dock, windows, _| {
        desk.separate_snowman(dock, windows)
            .map_err(|error| error.message())
    });
}

/// Runs `links` on the render thread from now on, for the screens at `frames`; links kept from
/// unchanged screens run on, the rest stop and their surfaces and buffers go with them.
fn run_links(links: Vec<Slot<Link>>, frames: &[Rect], work_areas: &[Rect]) {
    let run_loop = NSRunLoop::currentRunLoop();
    for slot in &links {
        if let Slot::New((link, _)) = slot {
            unsafe { link.addToRunLoop_forMode(&run_loop, NSRunLoopCommonModes) };
        }
    }
    let (links, old) = Slot::assemble(LINKS.take(), links);
    for (i, (((_, ticker), frame), work_area)) in
        links.iter().zip(frames).zip(work_areas).enumerate()
    {
        let s = ticker.ivars();
        s.screen.set(i);
        s.frame.set(*frame);
        s.work_area.set(*work_area);
    }
    LINKS.set(links);
    update_event_status();
    LEDGER.with(|l| l.take());
    for (link, _) in &old {
        link.invalidate();
    }
}

pub(crate) fn set_work_areas(work_areas: Vec<Rect>) {
    if RUN_LOOP.get().is_none() {
        return;
    }
    on_render_thread(move || {
        LINKS.with_borrow(|links| {
            for ((_, ticker), area) in links.iter().zip(&work_areas) {
                ticker.ivars().work_area.set(*area);
            }
        });
    });
}

/// Replaces the display links, when the screens change.
pub(crate) fn replace(links: Vec<Slot<Link>>, frames: Vec<Rect>, work_areas: Vec<Rect>) {
    let links = AssertSend(Cell::new(Some((links, frames, work_areas))));
    on_render_thread(move || {
        if let Some((links, frames, work_areas)) = links.0.take() {
            run_links(links, &frames, &work_areas);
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
pub(crate) fn spawn(links: Vec<Slot<Link>>, frames: Vec<Rect>, work_areas: Vec<Rect>) {
    let links = AssertSend((links, frames, work_areas));
    let (started, ready) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (links, frames, work_areas) = { links }.0;
        name_thread(c"render");
        let run_loop = NSRunLoop::currentRunLoop();
        // No screen means no link, and a run loop without a source would end for good.
        unsafe { run_loop.addPort_forMode(&NSPort::port(), NSRunLoopCommonModes) };
        let current = CFRunLoop::current().expect("run loop");
        RUN_LOOP.get_or_init(|| AssertSend(current));
        started.send(()).unwrap();
        unsafe {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
        }
        run_links(links, &frames, &work_areas);
        run_loop.run();
    });
    ready.recv().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::objects::HitKind;

    #[test]
    fn the_render_thread_waits_for_a_first_screen() {
        spawn(Vec::new(), Vec::new(), Vec::new());
        std::thread::sleep(Duration::from_millis(150));
        let (sender, heard) = std::sync::mpsc::channel();
        on_render_thread(move || sender.send(()).unwrap());
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(()));
    }

    fn hit_region(
        desk: &Desk,
        at: [f64; 2],
        windows: &[Window],
        dock: Option<Rect>,
    ) -> Option<Rect> {
        desk.hit_area(at, windows, dock, ObjectLayer::default(), false)
            .map(|a| a.rect)
    }

    #[test]
    fn only_front_objects_can_take_a_click_over_an_app_and_never_over_the_dock() {
        let mut desk = Desk::new(800., 500., &[]);
        let cover = Rect::new(0., 0., 800., 500.);
        let windows = [Window {
            id: 1,
            frame: cover,
            seen: 0.,
        }];
        let mut snow = Snow::new(800., 500., DENSITIES[0].1, 30.);
        desk.set_tree(true, true);
        desk.step_on_desktop(1. / 30., None, &[]);
        let [x, y] = desk.tree_base().unwrap();
        let trunk = [x, y - 9.];
        for layer in [ObjectLayer::Behind, ObjectLayer::Moving, ObjectLayer::Front] {
            let area = desk.hit_area(trunk, &windows, None, layer, false);
            assert_eq!(
                area.is_some_and(|a| a.kind == HitKind::Object { front: true }),
                layer == ObjectLayer::Front
            );
            assert!(
                desk.hit_area(trunk, &[], Some(cover), layer, false)
                    .is_none()
            );
            assert!(desk.grab(trunk, 0.));
            snow.set_desktop(&mut desk, layer);
            assert_eq!(snow.params().stand_flags != 0, layer != ObjectLayer::Behind);
            desk.release(0.1);
            snow.set_desktop(&mut desk, layer);
            assert_eq!(snow.params().stand_flags != 0, layer == ObjectLayer::Front);
        }

        for layer in [ObjectLayer::Behind, ObjectLayer::Moving, ObjectLayer::Front] {
            let result = desk.make_snowball(400., None, object_windows(layer, &windows), true);
            assert_eq!(result.is_ok(), layer == ObjectLayer::Front);
        }
        let ball = desk.balls().next().unwrap();
        for at in [[400., 492.], [407., 490.], [399., 485.]] {
            assert!(hit_region(&desk, at, &windows, None).is_none());
            let area = desk
                .hit_area(at, &windows, None, ObjectLayer::Front, false)
                .unwrap();
            assert_eq!(area.kind, HitKind::Object { front: true });
            assert!(area.rect.contains(at));
            assert!(area.rect.width.hypot(area.rect.height) <= 2. * (ball.r + 2.) + 1e-8);
            assert!(
                desk.hit_area(at, &[], Some(cover), ObjectLayer::Front, false)
                    .is_none()
            );
        }
        assert!(
            desk.hit_area([408., 499.], &windows, None, ObjectLayer::Front, false)
                .is_none()
        );
    }

    #[test]
    fn a_fully_faded_patch_cannot_be_grabbed_behind_a_moving_window() {
        let mut snow = Snow::new(800., 500., DENSITIES[0].1, 30.);
        let mut p = *snow.step(&[], &[]);
        p.fade_rect = [100., 300., 200., 100.];
        p.fade = 1.;
        assert!(faded_at(&p, [150., 345.]));
        assert!(!faded_at(&p, [90., 345.]));
        p.fade = 0.5;
        assert!(!faded_at(&p, [150., 345.]));
    }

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
    fn a_click_between_frames_rearms_the_same_hit_area() {
        let area = Area {
            rect: Rect::new(10., 10., 20., 20.),
            kind: HitKind::Object { front: false },
            front: false,
        };
        let last = Some((area, 5.));
        assert!(hover_due(last, Some(area), 5.06, 5.04));
        assert!(!hover_due(Some((area, 5.06)), Some(area), 5.12, 5.04));
        assert!(hover_due(last, None, 5.06, 5.04));
    }

    #[test]
    fn hover_is_told_on_change_and_every_second_while_on_a_ball() {
        let hover_due = |last, area, now| hover_due(last, area, now, 0.);
        let ball = Area {
            rect: Rect::new(10.0, 10.0, 20.0, 20.0),
            kind: HitKind::Object { front: false },
            front: false,
        };
        let moved = Area {
            rect: Rect::new(11.0, 10.0, 20.0, 20.0),
            ..ball
        };
        let cat = Area {
            kind: HitKind::Cat,
            ..ball
        };
        assert!(hover_due(
            Some((ball, 5.0)),
            Some(Area {
                kind: HitKind::Object { front: true },
                front: true,
                ..ball
            }),
            5.1
        ));
        assert!(hover_due(Some((ball, 5.0)), Some(cat), 5.1));
        assert!(hover_due(
            Some((cat, 5.0)),
            Some(Area { front: true, ..cat }),
            5.1
        ));
        assert!(!hover_due(None, None, 5.0));
        assert!(hover_due(None, Some(ball), 5.0));
        assert!(!hover_due(Some((ball, 5.0)), Some(ball), 5.9));
        assert!(hover_due(Some((ball, 5.0)), Some(ball), 6.1));
        assert!(hover_due(Some((ball, 5.0)), Some(moved), 5.1));
        assert!(hover_due(Some((ball, 5.0)), None, 5.1));
    }

    #[test]
    fn local_hour_cache_refreshes_once_per_minute_and_matches_wall_clock() {
        let mut cache = HourCache::new();
        let reads = Cell::new(0);
        let read = |value| {
            reads.set(reads.get() + 1);
            value
        };
        assert_eq!(cache.hour(10.0, || read(23)), 23);
        assert_eq!(reads.get(), 1);
        for frame in 1..1800 {
            let now = 10.0 + f64::from(frame) / 30.0;
            if now < 70.0 {
                assert_eq!(cache.hour(now, || read(0)), 23);
            }
        }
        assert_eq!(reads.get(), 1);
        assert_eq!(cache.hour(70.0, || read(24)), 0);
        assert_eq!(reads.get(), 2);
        assert!(local_hour_of(SystemTime::now()) < 24);
    }

    #[test]
    fn apply_phases_updates_each_screen_commit_phase_in_place() {
        let slots = [Cell::new(0.007), Cell::new(0.003)];
        let refresh = [Cell::new(60.), Cell::new(120.)];
        apply_rates(slots.iter().zip(&refresh), &[120, 60]);
        assert_eq!(refresh[0].get(), 120.);
        assert_eq!(slots[0].get(), 0.003);
        assert_eq!(slots[1].get(), 0.007);
        apply_rates(slots.iter().zip(&refresh), &[60]);
        assert_eq!(slots[0].get(), 0.007);
        assert_eq!(slots[1].get(), 0.007);
    }
}
