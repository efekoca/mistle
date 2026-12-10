//! Faz 0 snow scene spike: one WGSL scene (`snow.wgsl`) run on Metal directly, through naga's MSL
//! translation, or through wgpu, for the renderer A/B. Fixed seed; window tops come from the window
//! list, polled off the main thread.

mod metal;
mod via_wgpu;

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandQueue, MTLDevice, MTLTexture};

use crate::common::{VISIBLE, Win, copy_list, parse};

const SOURCE: &str = include_str!("snow.wgsl");
const SLOTS: usize = 16;
const COLS: usize = 1024;
const MAX_PARTICLES: usize = 20_000;
const PARTICLE_BYTES: usize = 32;
const HEIGHT_BYTES: usize = SLOTS * COLS * 4;
const WORKGROUP: usize = 64;

type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// Mirrors `Surface` in snow.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Surface {
    x0: f32,
    y: f32,
    width: f32,
    order: u32,
}

/// Mirrors `Params` in snow.wgsl (uniform layout, 560 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
struct Params {
    screen: [f32; 2],
    time: f32,
    dt: f32,
    count: u32,
    rects: u32,
    seed: u32,
    clear_mask: u32,
    wind: f32,
    deposit: f32,
    z_min: f32,
    z_max: f32,
    surface: [Surface; SLOTS],
    rect: [[f32; 4]; SLOTS],
}

impl Params {
    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts((self as *const Self).cast(), size_of::<Self>()) }
    }
}

/// Matches `BACK` in snow.wgsl: flakes at or below it fall behind windows.
const BACK: f32 = 0.35;

/// Which flakes a panel draws: all of them, or one side of the hybrid depth layout (a back panel
/// below windows and a front panel above them).
#[derive(Clone, Copy, PartialEq)]
pub enum Layer {
    All,
    Back,
    Front,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Renderer {
    Metal,
    Wgpu,
}

enum Backend {
    Metal(metal::Scene),
    Wgpu(via_wgpu::Scene),
}

pub struct Snow {
    params: Cell<Params>,
    frame: Cell<u64>,
    /// Window owning each slot; slot 0 is the screen bottom.
    slots: Cell<[Option<u32>; SLOTS]>,
    windows: Arc<Mutex<Vec<Win>>>,
    backend: Backend,
}

impl Snow {
    pub fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        screen: CGSize,
        count: u32,
        fps: f32,
        renderer: Renderer,
    ) -> Self {
        let started = Instant::now();
        let mut surface = [Surface::default(); SLOTS];
        surface[0] = Surface {
            x0: 0.0,
            y: screen.height as f32,
            width: screen.width as f32,
            order: 0,
        };
        let params = Params {
            screen: [screen.width as f32, screen.height as f32],
            time: 0.0,
            dt: 1.0 / fps,
            count: count.min(MAX_PARTICLES as u32),
            rects: 0,
            seed: 0x5eed,
            clear_mask: 0,
            wind: 1.5,
            deposit: 0.12,
            z_min: 0.0,
            z_max: 2.0,
            surface,
            rect: [[0.0; 4]; SLOTS],
        };
        let backend = match renderer {
            Renderer::Metal => Backend::Metal(metal::Scene::new(device, queue, &params)),
            Renderer::Wgpu => Backend::Wgpu(via_wgpu::Scene::new(device, &params)),
        };
        eprintln!("snow: shaders and init in {:?}", started.elapsed());
        Self {
            params: Cell::new(params),
            frame: Cell::new(0),
            slots: Cell::new([None; SLOTS]),
            windows: poll_windows(),
            backend,
        }
    }

    pub fn set_layer(&self, layer: Layer) {
        // The next float above BACK, so the back layer is z <= BACK as in the shader.
        let split = f32::from_bits(BACK.to_bits() + 1);
        let (z_min, z_max) = match layer {
            Layer::All => (0.0, 2.0),
            Layer::Back => (0.0, split),
            Layer::Front => (split, 2.0),
        };
        let mut p = self.params.get();
        (p.z_min, p.z_max) = (z_min, z_max);
        self.params.set(p);
    }

    pub fn count(&self) -> u32 {
        self.params.get().count
    }

    pub fn renderer(&self) -> &'static str {
        match self.backend {
            Backend::Metal(_) => "Metal (naga MSL)",
            Backend::Wgpu(_) => "wgpu",
        }
    }

    /// GPU time per frame in ms; recorded on the direct Metal path only.
    pub fn gpu_ms(&self) -> Vec<f64> {
        match &self.backend {
            Backend::Metal(scene) => scene.gpu_ms.borrow().clone(),
            Backend::Wgpu(_) => Vec::new(),
        }
    }

    /// Steps the simulation one frame and draws it into `target`. Returns how long it then waited
    /// for the GPU work, in ms: until scheduled on Metal, until completed on wgpu, which has no
    /// scheduled notification.
    pub fn render(&self, queue: &ProtocolObject<dyn MTLCommandQueue>, target: &Texture) -> f64 {
        let frame = self.frame.get();
        self.frame.set(frame + 1);
        let params = self.step(frame);
        let current = (frame % 2) as usize;
        match &self.backend {
            Backend::Metal(scene) => scene.render(queue, target, &params, current),
            Backend::Wgpu(scene) => scene.render(target, &params, current),
        }
    }

    /// Advances time and maps the latest window snapshot onto surface slots, keeping each window's
    /// snow in its slot while the window stays visible.
    fn step(&self, frame: u64) -> Params {
        let mut p = self.params.get();
        p.time = frame as f32 * p.dt;
        let windows = self.windows.lock().unwrap().clone();
        let mut slots = self.slots.get();
        let mut clear = 0u32;
        for (slot, owner) in slots.iter_mut().enumerate().skip(1) {
            if owner.is_some_and(|id| !windows.iter().any(|w| w.id == id)) {
                *owner = None;
                p.surface[slot] = Surface::default();
            }
        }
        for (order, w) in windows.iter().enumerate() {
            let slot = match slots.iter().position(|&o| o == Some(w.id)) {
                Some(slot) => slot,
                None => {
                    let Some(free) = (1..SLOTS).find(|&s| slots[s].is_none()) else {
                        continue;
                    };
                    slots[free] = Some(w.id);
                    clear |= 1 << free;
                    free
                }
            };
            let b = w.bounds;
            p.surface[slot] = Surface {
                x0: b.origin.x as f32,
                y: b.origin.y as f32,
                width: (b.size.width as f32).min((COLS * 2) as f32),
                order: order as u32,
            };
            p.rect[order] = [
                b.origin.x as f32,
                b.origin.y as f32,
                b.size.width as f32,
                b.size.height as f32,
            ];
        }
        p.rects = windows.len() as u32;
        p.surface[0].order = p.rects;
        p.clear_mask = clear;
        self.slots.set(slots);
        self.params.set(p);
        p
    }
}

/// Front-to-back visible app windows (layer 0), refreshed twice a second off the main thread.
fn poll_windows() -> Arc<Mutex<Vec<Win>>> {
    let windows = Arc::new(Mutex::new(Vec::new()));
    let shared = windows.clone();
    std::thread::spawn(move || {
        loop {
            let list: Vec<Win> = parse(&copy_list(VISIBLE, 0))
                .into_iter()
                .filter(|w| {
                    w.layer == 0 && w.bounds.size.width >= 120.0 && w.bounds.size.height >= 60.0
                })
                .take(SLOTS - 1)
                .collect();
            *shared.lock().unwrap() = list;
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    windows
}
