//! Spike: click-through overlay panels and the baseline cost of a transparent full-screen layer.
//!
//! Usage: overlay_probe <idle|link|present|offscreen|iosurface|iosurface-tint|iosurface-stall|metal|tint> <warmup-secs> <measure-secs> [report-path] [fps] [bare|timed] [full|small|double|hybrid|hybrid1x] [phase-ms] [sleep|timer|thread|at] [snow-count]
//! `bare` drops the per-frame present-time handler; `small` uses a 200×200 pt panel, `double` two panels per screen.
//! `hybrid` is the two-panel depth layout: a back panel just above the desktop icons, below app windows, draws
//! the far flakes; the overlay panel draws the rest. `hybrid1x` draws the back panel at 1x.
//! The last argument picks how a frame's commit is placed `phase-ms` after vsync:
//! - sleep:  the main-thread tick sleeps that long first (blocks the main thread; 0 commits at vsync)
//! - timer:  the tick arms a main-thread timer for display-link timestamp + phase
//! - thread: IOSurface only; the display link runs on a render thread that waits until timestamp + phase
//! - at:     present only; the drawable is presented at the display link's target timestamp + phase
//! - idle:    one transparent frame, then no presentation
//! - link:    display link ticking at the target rate, nothing rendered
//! - present: transparent clear + present every frame from an AppKit display link on the main thread
//! - offscreen: the same clear into a drawable-sized private texture, committed without presenting
//! - iosurface: the same clear into one of a few IOSurfaces, set as a plain layer's contents (no CAMetalLayer)
//! - iosurface-tint: same, with a faint tint every other second, for checking that updates reach the screen
//! - iosurface-stall: same, with a 100 ms main-thread stall every other second, a known answer for pacing analysis
//! - iosurface-snow: the snow scene from examples/snow instead of the clear; `[snow-count]` flakes, default 3000
//! - iosurface-snow-wgpu: the same scene rendered through wgpu
//! - metal:   same, driven by a CAMetalDisplayLink on a dedicated thread
//! - tint:    one faint visible frame, for checking click-through by hand

#[path = "../common/mod.rs"]
mod common;
#[path = "../snow/mod.rs"]
mod snow;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use common::*;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSPanel, NSScreen,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFRetained, CFType, CGRect, CGSize};
use objc2_core_graphics::{
    CGColorSpace, CGWindowLevelForKey, CGWindowLevelKey, kCGColorSpaceDisplayP3,
};
use objc2_foundation::{
    NSDate, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSTimer,
};
use objc2_io_surface::{IOSurfaceLockOptions, IOSurfaceRef};
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue,
    MTLCreateSystemDefaultDevice, MTLDevice, MTLDrawable, MTLLoadAction, MTLPixelFormat,
    MTLRenderPassDescriptor, MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};
use objc2_quartz_core::{
    CACurrentMediaTime, CADisplayLink, CAFrameRateRange, CALayer, CAMetalDisplayLink,
    CAMetalDisplayLinkDelegate, CAMetalDisplayLinkUpdate, CAMetalDrawable, CAMetalLayer,
    CATransaction,
};
use snow::{Layer, Renderer, Snow};

type Queue = Retained<ProtocolObject<dyn MTLCommandQueue>>;
type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type Presents = Arc<Mutex<Vec<f64>>>;
/// Locked by whichever thread commits and by the report; uncontended except at the end.
type Surfaces = Arc<Mutex<AssertSend<Vec<SurfaceTarget>>>>;

#[derive(Clone, Copy, PartialEq)]
enum Pacer {
    Sleep,
    Timer,
    Thread,
    At,
}

const CLEAR: MTLClearColor = MTLClearColor {
    red: 0.0,
    green: 0.0,
    blue: 0.0,
    alpha: 0.0,
};
const TINT: MTLClearColor = MTLClearColor {
    red: 0.0,
    green: 0.03,
    blue: 0.06,
    alpha: 0.12,
};

struct TickerIvars {
    queue: Queue,
    layers: Vec<Retained<CAMetalLayer>>,
    offscreen: Vec<Texture>,
    surfaces: Surfaces,
    tinted: bool,
    stall: bool,
    last_stall: Cell<u64>,
    presents: Vec<Presents>,
    timed: bool,
    pacer: Pacer,
    /// Seconds after vsync (`at`: after the target timestamp) at which a frame is committed.
    phase: f64,
    timer: OnceCell<Retained<NSTimer>>,
    /// Display-link timestamp and target timestamp of the current tick.
    vsync: Cell<(f64, f64)>,
    frames: Arc<AtomicU64>,
    skipped: Cell<u64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DWOverlayProbeTicker"]
    #[ivars = TickerIvars]
    struct Ticker;

    impl Ticker {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            let ivars = self.ivars();
            ivars.vsync.set((link.timestamp(), link.targetTimestamp()));
            match ivars.pacer {
                // The compositor latches ~0.5 ms after vsync, which is when a commit started at vsync
                // ends; committing at a fixed phase away from it removes the early/late frames.
                Pacer::Timer => {
                    let delay = link.timestamp() + ivars.phase - CACurrentMediaTime();
                    let at = NSDate::dateWithTimeIntervalSinceNow(delay.max(0.0));
                    ivars.timer.get().expect("timer").setFireDate(&at);
                    return;
                }
                Pacer::Sleep => std::thread::sleep(Duration::from_secs_f64(ivars.phase)),
                Pacer::Thread | Pacer::At => {}
            }
            self.frame();
        }

        #[unsafe(method(fire:))]
        fn fire(&self, _timer: &NSTimer) {
            self.frame();
        }
    }
);

impl Ticker {
    fn frame(&self) {
        let ivars = self.ivars();
        let count = |rendered: bool| {
            if rendered {
                ivars.frames.fetch_add(1, Relaxed);
            } else {
                ivars.skipped.set(ivars.skipped.get() + 1);
            }
        };
        let (vsync, target) = ivars.vsync.get();
        let at = (ivars.pacer == Pacer::At).then_some(target + ivars.phase);
        for (layer, presents) in ivars.layers.iter().zip(&ivars.presents) {
            count(render(
                &ivars.queue,
                layer,
                CLEAR,
                ivars.timed.then_some(presents),
                at,
            ));
        }
        for texture in &ivars.offscreen {
            clear_pass(&ivars.queue, texture, CLEAR).commit();
            count(true);
        }
        let second = CACurrentMediaTime() as u64;
        if ivars.stall && second % 2 == 0 && ivars.last_stall.get() != second {
            ivars.last_stall.set(second);
            std::thread::sleep(Duration::from_millis(100));
        }
        let tint = ivars.tinted && second % 2 == 0;
        for target in &ivars.surfaces.lock().unwrap().0 {
            count(target.present(&ivars.queue, if tint { TINT } else { CLEAR }, vsync));
        }
    }
}

struct RenderTickerIvars {
    queue: Queue,
    surfaces: Surfaces,
    phase: f64,
    frames: Arc<AtomicU64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DWOverlayProbeRenderTicker"]
    #[ivars = RenderTickerIvars]
    struct RenderTicker;

    impl RenderTicker {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            let ivars = self.ivars();
            let wait = link.timestamp() + ivars.phase - CACurrentMediaTime();
            if wait > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(wait));
            }
            for target in &ivars.surfaces.lock().unwrap().0 {
                if target.present(&ivars.queue, CLEAR, link.timestamp()) {
                    ivars.frames.fetch_add(1, Relaxed);
                }
            }
        }
    }
);

/// Runs `link` on a dedicated user-interactive thread, so waiting for the commit phase never blocks
/// the main thread.
fn spawn_render_thread(link: AssertSend<Retained<CADisplayLink>>, ticker: Retained<RenderTicker>) {
    let ticker = AssertSend(ticker);
    std::thread::spawn(move || {
        let (link, _ticker) = (link.into_inner(), ticker.into_inner());
        unsafe {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
            link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes);
        }
        NSRunLoop::currentRunLoop().run();
    });
}

struct MetalTickerIvars {
    queue: Queue,
    presents: Option<Presents>,
    frames: Arc<AtomicU64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DWOverlayProbeMetalTicker"]
    #[ivars = MetalTickerIvars]
    struct MetalTicker;

    unsafe impl NSObjectProtocol for MetalTicker {}

    unsafe impl CAMetalDisplayLinkDelegate for MetalTicker {
        #[unsafe(method(metalDisplayLink:needsUpdate:))]
        fn needs_update(&self, _link: &CAMetalDisplayLink, update: &CAMetalDisplayLinkUpdate) {
            let ivars = self.ivars();
            present(
                &ivars.queue,
                &update.drawable(),
                CLEAR,
                ivars.presents.as_ref(),
                None,
            );
            ivars.frames.fetch_add(1, Relaxed);
        }
    }
);

/// Core Animation and Metal objects may be used from any thread; the Rust bindings just don't mark
/// them `Send`.
struct AssertSend<T>(T);
unsafe impl<T> Send for AssertSend<T> {}

impl<T> AssertSend<T> {
    /// Moves the value out whole; a closure naming `.0` would capture only the non-`Send` field.
    fn into_inner(self) -> T {
        self.0
    }
}

/// Runs one CAMetalDisplayLink per layer on a dedicated thread's run loop.
fn spawn_metal_links(
    layers: AssertSend<Vec<Retained<CAMetalLayer>>>,
    presents: Vec<Option<Presents>>,
    frames: Arc<AtomicU64>,
    fps: f32,
) {
    std::thread::spawn(move || {
        let layers = layers.into_inner();
        let device = MTLCreateSystemDefaultDevice().expect("metal device");
        let queue = device.newCommandQueue().expect("command queue");
        let _links: Vec<_> = layers
            .iter()
            .zip(presents)
            .map(|(layer, presents)| {
                let ticker = MetalTicker::alloc().set_ivars(MetalTickerIvars {
                    queue: queue.clone(),
                    presents,
                    frames: frames.clone(),
                });
                let ticker: Retained<MetalTicker> = unsafe { msg_send![super(ticker), init] };
                let link =
                    CAMetalDisplayLink::initWithMetalLayer(CAMetalDisplayLink::alloc(), layer);
                link.setDelegate(Some(ProtocolObject::from_ref(&*ticker)));
                link.setPreferredFrameRateRange(CAFrameRateRange {
                    minimum: fps,
                    maximum: fps,
                    preferred: fps,
                });
                unsafe {
                    link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes)
                };
                (ticker, link)
            })
            .collect();
        NSRunLoop::currentRunLoop().run();
    });
}

/// Clears the next drawable and presents it. Returns false if no drawable was available.
/// `presents` collects present timestamps; `None` skips the per-frame handler to measure its cost.
/// `at` asks for presentation at that host time instead of as soon as possible.
fn render(
    queue: &Queue,
    layer: &CAMetalLayer,
    clear: MTLClearColor,
    presents: Option<&Presents>,
    at: Option<f64>,
) -> bool {
    let Some(drawable) = layer.nextDrawable() else {
        return false;
    };
    present(queue, &drawable, clear, presents, at);
    true
}

fn clear_pass(
    queue: &Queue,
    texture: &ProtocolObject<dyn MTLTexture>,
    clear: MTLClearColor,
) -> Retained<ProtocolObject<dyn MTLCommandBuffer>> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    color.setTexture(Some(texture));
    color.setLoadAction(MTLLoadAction::Clear);
    color.setStoreAction(MTLStoreAction::Store);
    color.setClearColor(clear);

    let commands = queue.commandBuffer().expect("command buffer");
    commands
        .renderCommandEncoderWithDescriptor(&pass)
        .expect("encoder")
        .endEncoding();
    commands
}

fn present(
    queue: &Queue,
    drawable: &ProtocolObject<dyn CAMetalDrawable>,
    clear: MTLClearColor,
    presents: Option<&Presents>,
    at: Option<f64>,
) {
    let commands = clear_pass(queue, &drawable.texture(), clear);
    if let Some(presents) = presents.cloned() {
        let on_present = RcBlock::new(move |d: NonNull<ProtocolObject<dyn MTLDrawable>>| {
            let t = unsafe { d.as_ref() }.presentedTime();
            if t > 0.0 {
                presents.lock().unwrap().push(t);
            }
        });
        unsafe { drawable.addPresentedHandler(RcBlock::as_ptr(&on_present)) };
    }
    let drawable = ProtocolObject::from_ref(drawable);
    match at {
        Some(t) => commands.presentDrawable_atTime(drawable, t),
        None => commands.presentDrawable(drawable),
    }
    commands.commit();
}

fn texture_descriptor(size: CGSize) -> Retained<MTLTextureDescriptor> {
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::BGRA8Unorm_sRGB,
            size.width as usize,
            size.height as usize,
            false,
        )
    };
    desc.setUsage(MTLTextureUsage::RenderTarget);
    desc
}

fn offscreen_texture(device: &ProtocolObject<dyn MTLDevice>, size: CGSize) -> Texture {
    let desc = texture_descriptor(size);
    desc.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(&desc)
        .expect("offscreen texture")
}

const SURFACES: usize = 3;

/// Counts translucent pixels whose colour bytes exceed their alpha byte: the compositor blends the bytes
/// as premultiplied, so such pixels come out brighter than intended.
fn premultiplied(surface: &IOSurfaceRef) -> String {
    unsafe { surface.lock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut()) };
    let (width, stride) = (surface.width(), surface.bytes_per_row());
    let base = surface.base_address().as_ptr() as *const u8;
    let (mut translucent, mut over, mut worst) = (0u64, 0u64, [0u8; 2]);
    for y in 0..surface.height() {
        let row = unsafe { std::slice::from_raw_parts(base.add(y * stride), width * 4) };
        for px in row.chunks_exact(4).filter(|px| px[3] > 0 && px[3] < 255) {
            let colour = px[0].max(px[1]).max(px[2]);
            translucent += 1;
            if colour > px[3] {
                over += 1;
                if colour - px[3] > worst[0] - worst[1] {
                    worst = [colour, px[3]];
                }
            }
        }
    }
    unsafe { surface.unlock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut()) };
    format!(
        "translucent pixels {translucent}, colour above alpha {over} ({:.1}%), largest excess colour {} at alpha {}",
        over as f64 * 100.0 / translucent.max(1) as f64,
        worst[0],
        worst[1]
    )
}

/// A plain layer whose contents swap between IOSurfaces we render into.
struct SurfaceTarget {
    layer: Retained<CALayer>,
    surfaces: Vec<(CFRetained<IOSurfaceRef>, Texture)>,
    front: Cell<usize>,
    ticks: Cell<u64>,
    /// Ticks at which the compositor still held the surface on screen: evidence it is displayed.
    front_in_use: Cell<u64>,
    scene: Option<Snow>,
    /// Per presented frame: commit end host time in s, wait for GPU scheduling in ms, commit end
    /// after the tick's vsync in ms.
    log: RefCell<Vec<(f64, f64, f64)>>,
}

impl SurfaceTarget {
    fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        size: CGSize,
        scale: f64,
        scene: Option<Snow>,
    ) -> Self {
        let surfaces = (0..SURFACES)
            .map(|_| {
                let surface = new_surface(size);
                let texture = device
                    .newTextureWithDescriptor_iosurface_plane(
                        &texture_descriptor(size),
                        &surface,
                        0,
                    )
                    .expect("surface texture");
                (surface, texture)
            })
            .collect();
        let layer = CALayer::new();
        layer.setOpaque(false);
        layer.setContentsScale(scale);
        Self {
            layer,
            surfaces,
            front: Cell::new(0),
            ticks: Cell::new(0),
            front_in_use: Cell::new(0),
            scene,
            log: RefCell::default(),
        }
    }

    /// Clears a surface the compositor is not holding and makes it the layer's contents.
    fn present(&self, queue: &Queue, clear: MTLClearColor, vsync: f64) -> bool {
        let front = self.front.get();
        self.ticks.set(self.ticks.get() + 1);
        if self.surfaces[front].0.is_in_use() {
            self.front_in_use.set(self.front_in_use.get() + 1);
        }
        let Some(back) = (0..SURFACES).find(|&i| i != front && !self.surfaces[i].0.is_in_use())
        else {
            return false;
        };
        let (surface, texture) = &self.surfaces[back];
        let wait_ms = match &self.scene {
            Some(scene) => scene.render(queue, texture),
            None => {
                let commands = clear_pass(queue, texture, clear);
                commands.commit();
                // The compositor must not read the surface before its GPU work is queued.
                let waited = Instant::now();
                commands.waitUntilScheduled();
                waited.elapsed().as_secs_f64() * 1e3
            }
        };
        let contents: &CFType = surface;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        unsafe { self.layer.setContents(Some(contents.as_ref())) };
        CATransaction::commit();
        let done = CACurrentMediaTime();
        self.log
            .borrow_mut()
            .push((done, wait_ms, (done - vsync) * 1e3));
        self.front.set(back);
        true
    }
}

fn metal_layer(
    device: &ProtocolObject<dyn MTLDevice>,
    size: CGSize,
    scale: f64,
) -> Retained<CAMetalLayer> {
    let layer = CAMetalLayer::new();
    layer.setDevice(Some(device));
    layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm_sRGB);
    layer
        .setColorspace(CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).as_deref());
    layer.setOpaque(false);
    layer.setMaximumDrawableCount(2);
    layer.setContentsScale(scale);
    layer.setDrawableSize(size);
    layer
}

fn make_panel(
    mtm: MainThreadMarker,
    frame: CGRect,
    layer: &CALayer,
    below_windows: bool,
) -> Retained<NSPanel> {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    // Must precede ordering front: a full-screen overlay that takes clicks locks the desktop.
    panel.setIgnoresMouseEvents(true);
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setOpaque(false);
    panel.setHasShadow(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    let level = if below_windows {
        CGWindowLevelForKey(CGWindowLevelKey::DesktopIconWindowLevelKey) + 1
    } else {
        CGWindowLevelForKey(CGWindowLevelKey::OverlayWindowLevelKey)
    };
    panel.setLevel(level as isize);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );

    let view = panel.contentView().expect("content view");
    // Layer-hosting view: assign the layer before enabling wantsLayer.
    view.setLayer(Some(layer));
    view.setWantsLayer(true);
    panel.orderFrontRegardless();
    panel
}

/// Rate, interval percentiles and late intervals (≥ 1.5× the target) of event times in seconds.
fn pacing(times: &[f64], secs: f64, target_ms: f64) -> String {
    let gap = |w: &[f64]| (w[1] - w[0]) * 1e3;
    let mut gaps: Vec<f64> = times.windows(2).map(gap).collect();
    if gaps.is_empty() {
        return format!("{} in window", times.len());
    }
    // Presentation times sit on refresh boundaries; at 60 Hz a one-refresh slip of a 30 fps frame is
    // exactly 1.5x, so the threshold needs a little slack.
    let late: Vec<String> = times
        .windows(2)
        .filter(|w| gap(w) >= 1.5 * target_ms - 1.0)
        .map(|w| format!("+{:.2}s {:.0}ms", w[0] - times[0], gap(w)))
        .collect();
    let mut by_ms = BTreeMap::new();
    for g in &gaps {
        *by_ms.entry(g.round() as i64).or_insert(0) += 1;
    }
    let s = stats(&mut gaps);
    format!(
        "{} ({:.1}/s) · interval p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms · by ms {:?} · >= {:.0} ms: {} ({:.2}%) {}",
        times.len(),
        times.len() as f64 / secs,
        s.p50,
        s.p95,
        s.max,
        by_ms,
        1.5 * target_ms,
        late.len(),
        late.len() as f64 * 100.0 / gaps.len() as f64,
        late[..late.len().min(12)].join(", ")
    )
}

/// Process (user, system) CPU seconds.
fn rusage_cpu_secs() -> (f64, f64) {
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) };
    let secs = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    (secs(u.ru_utime), secs(u.ru_stime))
}

pub(super) fn run() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map_or("idle", String::as_str).to_owned();
    let warmup: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let measure: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(30.0);
    let report_path = args.get(4).cloned();
    let fps: f32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let timed = args.get(6).is_none_or(|s| s != "bare");
    let geometry = args.get(7).map_or("full", String::as_str).to_owned();
    let phase_ms: f64 = args.get(8).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let pacer_name = args.get(9).map_or("sleep", String::as_str).to_owned();
    let pacer = match pacer_name.as_str() {
        "sleep" => Pacer::Sleep,
        "timer" => Pacer::Timer,
        "thread" => Pacer::Thread,
        "at" => Pacer::At,
        other => panic!("unknown pacer {other}"),
    };

    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let device = MTLCreateSystemDefaultDevice().expect("metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let screens = NSScreen::screens(mtm);
    let per_screen: &[Layer] = match geometry.as_str() {
        "double" => &[Layer::All, Layer::All],
        "hybrid" | "hybrid1x" => &[Layer::Back, Layer::Front],
        _ => &[Layer::All],
    };
    let targets: Vec<(CGRect, f64, Layer)> = screens
        .iter()
        .flat_map(|s| per_screen.iter().map(move |&l| (s.clone(), l)))
        .map(|(s, l)| {
            let mut frame = s.frame();
            if geometry == "small" {
                frame.size = CGSize::new(200.0, 200.0);
            }
            let scale = if geometry == "hybrid1x" && l == Layer::Back {
                1.0
            } else {
                s.backingScaleFactor()
            };
            (frame, scale, l)
        })
        .collect();
    let pixels = |f: CGRect, scale: f64| CGSize::new(f.size.width * scale, f.size.height * scale);
    let snow_count: u32 = args.get(10).and_then(|s| s.parse().ok()).unwrap_or(3000);
    let iosurface = mode.starts_with("iosurface");
    let surfaces: Vec<SurfaceTarget> = targets
        .iter()
        .filter(|_| iosurface)
        .map(|&(f, scale, l)| {
            let renderer = match mode.as_str() {
                "iosurface-snow" => Some(Renderer::Metal),
                "iosurface-snow-wgpu" => Some(Renderer::Wgpu),
                _ => None,
            };
            let scene = renderer.map(|r| {
                let scene = Snow::new(&device, &queue, f.size, snow_count, fps, r);
                scene.set_layer(l);
                scene
            });
            SurfaceTarget::new(&device, pixels(f, scale), scale, scene)
        })
        .collect();
    let layers: Vec<Retained<CAMetalLayer>> = targets
        .iter()
        .filter(|_| !iosurface)
        .map(|&(f, scale, _)| metal_layer(&device, pixels(f, scale), scale))
        .collect();
    let hosted = layers
        .iter()
        .map(|l| -> &CALayer { l })
        .chain(surfaces.iter().map(|t| &*t.layer));
    let panels: Vec<_> = targets
        .iter()
        .zip(hosted)
        .map(|(&(frame, _, l), layer)| make_panel(mtm, frame, layer, l == Layer::Back))
        .collect();
    let presents: Vec<Presents> = layers.iter().map(|_| Presents::default()).collect();

    let first = if mode == "tint" { TINT } else { CLEAR };
    for (layer, p) in layers.iter().zip(&presents) {
        render(&queue, layer, first, Some(p), None);
    }
    for target in &surfaces {
        target.present(&queue, CLEAR, CACurrentMediaTime());
    }
    let surfaces: Surfaces = Arc::new(Mutex::new(AssertSend(surfaces)));
    let link_for = |target: &AnyObject| {
        let link = unsafe {
            screens
                .objectAtIndex(0)
                .displayLinkWithTarget_selector(target, sel!(tick:))
        };
        link.setPreferredFrameRateRange(CAFrameRateRange {
            minimum: fps,
            maximum: fps,
            preferred: fps,
        });
        link
    };

    let frames = Arc::new(AtomicU64::new(0));
    if pacer == Pacer::Thread {
        let ticker = RenderTicker::alloc().set_ivars(RenderTickerIvars {
            queue: queue.clone(),
            surfaces: surfaces.clone(),
            phase: phase_ms / 1e3,
            frames: frames.clone(),
        });
        let ticker: Retained<RenderTicker> = unsafe { msg_send![super(ticker), init] };
        spawn_render_thread(AssertSend(link_for(&ticker)), ticker);
    }
    if mode == "metal" {
        let timed_presents = presents.iter().map(|p| timed.then(|| p.clone())).collect();
        spawn_metal_links(
            AssertSend(layers.clone()),
            timed_presents,
            frames.clone(),
            fps,
        );
    }
    let offscreen = match mode.as_str() {
        "offscreen" => layers
            .iter()
            .map(|l| offscreen_texture(&device, l.drawableSize()))
            .collect(),
        _ => Vec::new(),
    };
    let ticker = Ticker::alloc(mtm).set_ivars(TickerIvars {
        queue,
        layers: if mode == "present" {
            layers
        } else {
            Vec::new()
        },
        offscreen,
        surfaces: surfaces.clone(),
        tinted: mode == "iosurface-tint",
        stall: mode == "iosurface-stall",
        last_stall: Cell::new(0),
        presents: presents.clone(),
        timed,
        pacer,
        phase: phase_ms / 1e3,
        timer: OnceCell::new(),
        vsync: Cell::default(),
        frames: frames.clone(),
        skipped: Cell::new(0),
    });
    let ticker: Retained<Ticker> = unsafe { msg_send![super(ticker), init] };
    if pacer == Pacer::Timer {
        // Fires only when a tick moves its date forward.
        let timer = unsafe {
            NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                1e6,
                &ticker,
                sel!(fire:),
                None,
                true,
            )
        };
        timer.setTolerance(0.0);
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        let _ = ticker.ivars().timer.set(timer);
    }
    let link = (pacer != Pacer::Thread
        && matches!(
            mode.as_str(),
            "present"
                | "offscreen"
                | "iosurface"
                | "iosurface-tint"
                | "iosurface-stall"
                | "iosurface-snow"
                | "iosurface-snow-wgpu"
                | "link"
        ))
    .then(|| {
        let link = link_for(&ticker);
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes) };
        link
    });

    let mut r = Report::new();
    r.line(format!(
        "# overlay probe · mode={mode} · {fps} fps · present handler: {timed} · geometry: {geometry} · commit phase +{phase_ms} ms ({pacer_name}) · warmup {warmup} s · measure {measure} s"
    ));
    r.line(header());
    r.line(permissions());
    for s in screens.iter() {
        let f = s.frame();
        r.line(format!(
            "screen: {}x{} pt @{}x, max {} fps",
            f.size.width,
            f.size.height,
            s.backingScaleFactor(),
            s.maximumFramesPerSecond()
        ));
    }
    if mode == "tint" {
        r.line("tint visible: check clicks, other Spaces, full-screen apps and Mission Control");
    }

    let ws = window_server_pid().unwrap_or_default();
    let start = Rc::new(Cell::new(
        None::<(Instant, (f64, f64), u64, Option<f64>, f64, u64)>,
    ));
    let begin = {
        let start = start.clone();
        let ws = ws.clone();
        let frames = frames.clone();
        RcBlock::new(move |_: NonNull<NSTimer>| {
            start.set(Some((
                Instant::now(),
                rusage_cpu_secs(),
                thread_cpu_ns(),
                process_cpu_secs(&ws),
                CACurrentMediaTime(),
                frames.load(Relaxed),
            )));
        })
    };
    let r = RefCell::new(r);
    let finish = RcBlock::new(move |_: NonNull<NSTimer>| {
        let mut r = r.borrow_mut();
        let (t0, (user0, sys0), main0, ws0, host0, frames0) =
            start.get().expect("measurement started");
        let secs = t0.elapsed().as_secs_f64();
        let per_sec = |d: f64| format!("{:.1} ms/s", d * 1e3 / secs);
        let (user, sys) = rusage_cpu_secs();
        r.line(format!(
            "agent CPU: {} (user {}, system {}; main thread {})",
            per_sec(user + sys - user0 - sys0),
            per_sec(user - user0),
            per_sec(sys - sys0),
            per_sec((thread_cpu_ns() - main0) as f64 / 1e9)
        ));
        r.line(format!(
            "WindowServer CPU: {}",
            process_cpu_secs(&ws)
                .zip(ws0)
                .map_or("n/a".into(), |(a, b)| per_sec(a - b))
        ));
        r.line(format!(
            "frames rendered: {:.1}/s · skipped (no drawable or free surface): {}",
            (frames.load(Relaxed) - frames0) as f64 / secs,
            ticker.ivars().skipped.get()
        ));
        let surfaces = surfaces.lock().unwrap();
        for (i, t) in surfaces.0.iter().enumerate() {
            r.line(format!(
                "surface target {i}: front surface in use at {:.1}% of ticks",
                t.front_in_use.get() as f64 * 100.0 / t.ticks.get().max(1) as f64
            ));
            if let Some(scene) = &t.scene {
                let mut gpu = scene.gpu_ms();
                let gpu = if gpu.is_empty() {
                    "GPU time not recorded".into()
                } else {
                    let s = stats(&mut gpu);
                    format!(
                        "GPU per frame p50 {:.3} ms, p95 {:.3} ms, max {:.3} ms (whole run)",
                        s.p50, s.p95, s.max
                    )
                };
                r.line(format!(
                    "surface target {i} snow: {} flakes · {} · {gpu}",
                    scene.count(),
                    scene.renderer()
                ));
                r.line(format!(
                    "surface target {i} last frame: {}",
                    premultiplied(&t.surfaces[t.front.get()].0)
                ));
            }
        }
        let target_ms = 1e3 / fps as f64;
        for (i, p) in presents.iter().enumerate() {
            let times: Vec<f64> = p
                .lock()
                .unwrap()
                .iter()
                .copied()
                .filter(|&t| t >= host0)
                .collect();
            r.line(format!(
                "screen {i} presents: {}",
                pacing(&times, secs, target_ms)
            ));
        }
        for (i, t) in surfaces.0.iter().enumerate() {
            let log = t.log.borrow();
            let window: Vec<(f64, f64, f64)> =
                log.iter().copied().filter(|&(c, ..)| c >= host0).collect();
            let commits: Vec<f64> = window.iter().map(|&(c, ..)| c).collect();
            r.line(format!(
                "surface target {i} commits: {}",
                pacing(&commits, secs, target_ms)
            ));
            if window.is_empty() {
                continue;
            }
            let mut waits: Vec<f64> = window.iter().map(|&(_, w, _)| w).collect();
            let s = stats(&mut waits);
            r.line(format!(
                "surface target {i} schedule wait: p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms, over 16 ms: {}",
                s.p50,
                s.p95,
                s.max,
                waits.iter().filter(|&&w| w > 16.0).count()
            ));
            // Must stay clear of the compositor's start (~0.5 ms after vsync) and of the next vsync.
            let mut ends: Vec<f64> = window.iter().map(|&(.., e)| e).collect();
            let s = stats(&mut ends);
            r.line(format!(
                "surface target {i} commit end after vsync: p5 {:.2} ms, p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms",
                ends[ends.len() / 20],
                s.p50,
                s.p95,
                s.max
            ));
        }
        r.save(report_path.clone());
        std::process::exit(0);
    });
    unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(warmup, false, &begin);
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(warmup + measure, false, &finish);
    }
    let _keep = (panels, link);
    app.run();
}
