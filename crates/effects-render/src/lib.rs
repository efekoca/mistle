//! GPU particle simulation, snow accumulation and drawing, independent of the platform renderer: the
//! WGSL source, the buffer layouts it expects and the per-frame parameters.

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::ops::Range;

pub mod atlas;
#[cfg(feature = "bake")]
pub mod bake;
pub mod cat;
pub mod character;
mod density;
mod dock;
pub mod flake_atlas;
mod gather;
pub mod lights;
pub mod motion;
pub use gather::{faded_at, object_windows};
pub mod piles;
pub mod plow;
pub mod shatter;
pub mod star_path;
pub mod tree;
pub mod visitor;

use bytemuck::{Pod, Zeroable};
pub use effects_core::catches_snow;
use effects_core::objects::{BALLS, Ball, Places};
use effects_core::plow::BLADE_RUNOUT;
use effects_core::star_path::Stage;
use effects_core::weather::Weather;
use effects_core::{
    DEFAULT_WIND, Density, FlakeMode, FlakeSize, Rect, SnowmanStyle, WINDS, Wind, Window,
};

pub const SNOW_WGSL: &str = concat!(
    include_str!("../../../shaders/snow.wgsl"),
    "\n",
    include_str!("../../../shaders/tire.wgsl"),
    "\n",
    include_str!("../../../shaders/footprint.wgsl"),
);

pub const SHATTER_WGSL: &str = include_str!("../../../shaders/shatter.wgsl");

/// Accumulation surfaces: slot 0 is the screen bottom, `DOCK` the Dock, the others belong to
/// windows.
pub const SLOTS: usize = 16;
pub const DOCK: usize = SLOTS - 1;
/// Windows that can hide the snow behind them, with the Dock: more than have a pile, since panels
/// and small windows hide it too.
pub const RECTS: usize = 32;
/// The window slots, as a mask.
const WINDOW_SLOTS: u32 = (1 << DOCK) - 2;
const PLOW_FIRS: u32 = 1 << 3;
pub const COLS: usize = 1024;
const COL_W: f32 = 2.0;
pub const MAX_PARTICLES: usize = 20_000;
/// Particles after the flakes for clumps of thrown snow, used in turn: enough for every pile to
/// fall in the same frame.
pub const DEBRIS: usize = SLOTS * COLS;
/// Seconds a clump lives at most.
const DEBRIS_LIFE: f32 = 4.0;
/// Whole turns for every periodic shader frequency (~63 min), so wrapping `params.time` and
/// `params.crystal_time` keeps `f32` precision after days of uptime without popping.
const CLOCK_TURNS: f64 = 600.0;
pub const CLOCK_PERIOD: f64 = CLOCK_TURNS * std::f64::consts::TAU;
pub const PARTICLE_BYTES: usize = 40;
/// Free balls that can press the snow in one frame; mirrors `grooves` in snow.wgsl.
const GROOVES: usize = 4;
pub const HEIGHT_BYTES: usize = SLOTS * COLS * 4;
/// Offset in `u32` elements of the per-slot peak heights trailing the height and slope rows.
pub const PEAKS_OFFSET: usize = 2 * SLOTS * COLS;
/// Heights, packed slope limits, and per-slot peak heights for async readback.
pub const BED_SIZE: usize = PEAKS_OFFSET + SLOTS;
/// Byte size of the per-slot peak heights buffer (`[u32; SLOTS]`).
pub const PEAK_BYTES: usize = SLOTS * size_of::<u32>();
/// Pile heights are stored in fixed point, this many to a point.
const FIXED: f64 = 256.0;
/// Ignore tiny ambient snowfall overshoots when tracking packed snow above the ambient cap.
const HEAP_THRESHOLD: f32 = 0.375;
/// Extra vertical draw headroom above a packed peak for steep rims and Catmull-Rom overshoot.
const HEAP_CUSHION: f32 = 2.0;
pub const WORKGROUP: usize = 64;

/// Reduce Motion: less wind, never more than a share of the default, and fewer large foreground
/// flakes. Provisional, not yet tuned on screen.
const REDUCED_WIND: f32 = 0.4;
const REDUCED_FRONT: f32 = 0.3;

/// Far flakes fade around a window while it moves, since their mask trails it on screen by a few
/// frames. Seconds to fade out, to stay faded after the last move and to come back.
const FADE_IN: f32 = 0.1;
const FADE_HOLD: f32 = 0.25;
const FADE_OUT: f32 = 0.3;
/// Points around the region, at least; twice the last step's shift covers the mask's lag.
const FADE_MARGIN: f32 = 24.0;

/// A window that stops short, brakes hard or turns back throws part of its pile. Provisional, not yet tuned on
/// screen. Readings further apart than `GAP` seconds can't tell a throw from a jump, so they
/// restart a window's track.
const GAP: f64 = 0.09;
/// Speed is averaged over at least `SPAN`; a window that has not moved for `STILL` has stopped.
const SPAN: f64 = 0.06;
const STILL: f64 = 0.04;
/// Share of its speed a window must reverse within one span to count as turning back. Braking hard,
/// it keeps at most `KEEP`, and at least `SUDDEN` of its speed goes beyond what the slowing of the
/// span before foretold: a hand easing a window to rest slows down steadily.
const TURN: f64 = 0.3;
const KEEP: f64 = 0.2;
const SUDDEN: f64 = 0.7;
/// Speeds in points per second: the least that throws snow, and the least that throws the most.
const FLING: f64 = 600.0;
const FLING_FULL: f64 = 2000.0;
/// Most of a pile one throw takes, as a share of its bands.
const TEAR_MAX: f32 = 0.8;
/// Reduce Motion throws this share of the snow, this much slower.
const REDUCED_TEAR: f32 = 0.4;
/// The share shed by a window that closed on screen: all of its pile drops, unkicked.
const SPILL: f32 = 1.0;

/// How hard snow grips a moving window: the most its speed across the screen changes per second, in
/// points per second squared. A window that speeds up or slows down harder leaves it sliding.
/// Provisional, not yet tuned on screen.
const GRIP: f64 = 4000.0;
/// The window's speed that the snow follows is fitted over this long: over a shorter span, or as a
/// plain difference, the window server's 60 Hz steps make it jitter enough to rock the pile in a
/// steady drag.
const SLIDE_SPAN: f64 = 0.1;
/// Snow lagging the window by less than this, in points per second, holds: what is left of the
/// window server's steps in its fitted speed does not move the pile.
const STICK: f64 = 250.0;

/// The pointer sweeps snow within `REACH` points of its path, once it has moved `STIR` since the
/// reading the path starts from; readings more than `PAUSE` seconds apart start over. Swept snow
/// flies at the pointer's speed, at most `SWEEP_MAX`. Provisional, not yet tuned on screen.
const REACH: f32 = 4.0;
const STIR: f64 = 0.5;
const PAUSE: f64 = 0.25;
const SWEEP_MAX: f64 = 1500.0;

/// Mirrors `Surface` in snow.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Surface {
    pub x0: f32,
    pub y: f32,
    pub width: f32,
    pub order: u32,
    /// Velocity of the snow this surface throws, or spills off its ends as it slides, this frame,
    /// in points per second.
    pub vel: [f32; 2],
    /// Share of the pile's bands thrown this frame.
    pub shed: f32,
    /// First clump particle of the throw, one per column.
    pub debris: u32,
    /// Columns the pile moves by this frame, so that it stays put on screen as the surface changes
    /// width or slides along it, and the columns it had before; none if it stayed.
    pub shift: i32,
    pub had: u32,
    /// Wide floors and windows stretch their columns to fit. Keep both scales in the
    /// uniform so landing and drawing can map points to columns without a division.
    col_w: f32,
    inv_col_w: f32,
}

impl Default for Surface {
    fn default() -> Self {
        Self::with_width(0.0)
    }
}

impl Surface {
    fn with_width(width: f32) -> Self {
        let col_w = COL_W.max(width / COLS as f32);
        Self {
            width,
            col_w,
            inv_col_w: col_w.recip(),
            ..Self::zeroed()
        }
    }

    /// Throws `shed` of the pile's bands at `vel`, as clumps out of `ring`.
    fn throw(&mut self, shed: f32, vel: [f32; 2], ring: &mut Ring) {
        (self.shed, self.vel, self.debris) = (shed, vel, ring.take(self.columns()));
    }

    /// Moves the pile `shift` columns, from `had` columns to this surface's width; what is left
    /// outside falls as clumps out of `ring`. Returns whether anything does.
    fn resize(&mut self, shift: i32, had: i32, ring: &mut Ring) -> bool {
        // The shader numbers what falls off the right end from that end on, so a pile that lands
        // wholly beyond it has no first ones.
        let skip = (-shift - self.columns()).max(0);
        let fell = shift.clamp(0, had) + (had - self.columns() - shift).max(0) - skip;
        (self.shift, self.had) = (shift, had as u32);
        self.debris = Ring::before(ring.take(fell), skip);
        fell > 0
    }

    fn columns(&self) -> i32 {
        (self.width * self.inv_col_w).ceil().min(COLS as f32) as i32
    }
}

/// The clumps, handed out in turn. A frame never needs more than there are.
#[derive(Clone, Copy, Default)]
struct Ring {
    next: u32,
    /// How many of them, from the first on, have been taken since none was flying.
    used: u32,
}

impl Ring {
    const ALL: i32 = DEBRIS as i32;

    /// Takes `count` clumps and returns the first.
    fn take(&mut self, count: i32) -> u32 {
        let first = self.next;
        self.next = (first as i32 + count).rem_euclid(Self::ALL) as u32;
        self.used = (self.used as i32 + count).min(Self::ALL) as u32;
        first
    }

    /// The clump `skip` places before `first`.
    fn before(first: u32, skip: i32) -> u32 {
        (first as i32 - skip).rem_euclid(Self::ALL) as u32
    }
}

/// Where a surface last caught snow, and the part of a column its pile is off by after width
/// changes.
#[derive(Clone, Copy, Default)]
struct Placement {
    at: Option<(f64, f32)>,
    carry: f64,
}

impl Placement {
    /// Places the surface at `x`. If its width changed, returns the columns its pile
    /// moves by to stay put on screen, and the columns it had. A surface that moves as it changes
    /// width, both edges the same way, carries its pile.
    fn place(&mut self, x: f64, surface: &Surface) -> Option<(i32, i32)> {
        let (was, width) = self.at.replace((x, surface.width))?;
        if surface.width == width {
            return None;
        }
        let old = Surface::with_width(width);
        let had = old.columns();
        let left = x - was;
        let shrink = f64::from(width) - f64::from(surface.width);
        let right = left - shrink;
        let moved = left * right > 0.0;
        let shift = if old.col_w != surface.col_w {
            // The shader can shift but not resample. Anchor the fixed edge by assigning
            // only the columns gained or lost to each edge in proportion to its travel.
            self.carry = 0.0;
            let share = if moved { 0.0 } else { left / shrink };
            (f64::from(had - surface.columns()) * share).round() as i32
        } else if moved {
            0
        } else {
            self.carry += left / f64::from(surface.col_w);
            let shift = self.carry.round();
            self.carry -= shift;
            shift as i32
        };
        Some((shift, had))
    }
}

/// Mirrors `Params` in snow.wgsl (uniform layout).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Params {
    pub screen: [f32; 2],
    pub time: f32,
    pub dt: f32,
    pub count: u32,
    pub rects: u32,
    pub seed: u32,
    /// Low bits clear entire piles. High bits clear only tracks when a pile changes screens.
    pub clear_mask: u32,
    /// The wind's swirl strength.
    pub wind: f32,
    pub deposit: f32,
    pub front_share: f32,
    pub front_alpha: f32,
    /// Slots whose pile is kept but neither drawn nor caught on: the window is off screen or
    /// catches no snow for now.
    pub hold_mask: u32,
    /// How far far flakes fade inside `fade_rect`, 0 to 1.
    pub fade: f32,
    /// Clump particles to run and draw after the flakes: all that may be flying.
    pub debris: u32,
    /// The wind's drift to the right at the height of a gust, in points per second.
    pub drift: f32,
    pub surface: [Surface; SLOTS],
    pub rect: [[f32; 4]; RECTS],
    pub fade_rect: [f32; 4],
    /// The pointer's path this frame, from x, y to x, y, and the velocity of the snow it sweeps.
    pub sweep: [f32; 4],
    pub sweep_vel: [f32; 2],
    /// Slots the pointer may sweep this frame, and how far from its path it reaches.
    pub sweep_mask: u32,
    pub reach: f32,
    /// Slots that catch no snow: windows are kept clean.
    pub clean_mask: u32,
    pub ball_count: u32,
    /// Where a ball rolled along the floor this frame, from x to x: it picks up the snow there.
    pub scoop: [f32; 2],
    /// Where it rolled on the Dock, also in screen coordinates.
    pub dock_scoop: [f32; 2],
    /// The lowered blade's previous and current tip, in screen points.
    pub plow: [f32; 2],
    /// Only the floor or the Dock. SLOTS means the blade is up.
    pub plow_slot: u32,
    /// Bit 0 starts a fresh granular bed. Bit 1 damps airborne motion.
    /// Bit 2 keeps the Dock edge fade active even after the blade lifts.
    /// Bit 3 replaces that fade with the occluding firs.
    pub plow_flags: u32,
    /// Rear axle path. Unlike the blade, it keeps touching snow on the way out.
    pub tire: [f32; 2],
    pub tire_slot: u32,
    /// Low bits select visible tracks. Only boots (upper bits) affect flake settling.
    pub track_mask: u32,
    /// Planted sole centre and this step's share of the landing impulse.
    pub foot_x: f32,
    pub foot_load: f32,
    /// Left and right support points, load transfer and surface index plus one.
    pub boots: [f32; 4],
    /// Window radius, inset at 45 degrees, inverse taper width and squared radius.
    pub window_corner: [f32; 4],
    /// The Dock's glass has a different curvature from a window's title bar.
    pub dock_corner: [f32; 4],
    /// The Dock's glass in its rectangle: the gaps on its left, right and lower side, and its radius.
    pub dock_glass: [f32; 4],
    /// Desktop objects' balls in drawing order: centre, radius and how far each has rolled.
    pub balls: [[f32; 4]; BALLS],
    /// Bit i follows the same drawing order as balls. Only active objects cross app windows.
    pub foreground_balls: u32,
    /// Bit 0: the tree is before the windows. Bits 1 and 2: it and the Cozy Box are over the Dock.
    pub stand_flags: u32,
    /// Check the roller's centre against the same window mask as its pixels.
    pub scoop_radii: [f32; 2],
    /// Under-load half extents, contact strength and a stable surface seed.
    pub ball_shape: [[f32; 4]; BALLS],
    /// Top and bottom contacts, each a centre distance and half-width in points.
    pub ball_seams: [[f32; 4]; BALLS],
    /// Appearance only. Never feed the drawn diameter back into the simulation.
    pub crystal_mode: u32,
    pub crystal_scale: f32,
    pub crystal_time: f32,
    pub crystal_accents: u32,
    /// One pointer stroke uses the scoop counter exclusively. SLOTS when idle.
    pub gather_slot: u32,
    pub gather_limit: u32,
    pub return_x: f32,
    pub return_units: u32,
    pub gather_columns: [i32; 2],
    /// Remaining loose area per rolling path in fixed-point units. Zero for unmetered paths.
    pub scoop_limit: u32,
    pub return_radius: f32,
    /// The ball being gathered: index, how much it still rides on the snow, surface, and how
    /// much of that snow lies in front of it.
    pub clump: [f32; 4],
    /// Snow pressed by free balls: from x to x, radius to test against windows, and surface.
    pub grooves: [[f32; 4]; GROOVES],
    /// Live cat contact spans at the snow crest: `(left_x, right_x, lift_pt, slot + 1)`.
    pub cat_contact: [[f32; 4]; 4],
    /// One-shot cat contacts: (x, slot + 1, near side, 0) for a paw,
    /// (x, slot + 1, depth, radius) for a resting body.
    pub paw_prints: [[f32; 4]; 4],
    /// Extra vertical draw bounds for packed snow above the ambient snowfall cap.
    pub heap: [[f32; 4]; SLOTS / 4],
    /// The first flake that isn't replaced when it lands, the radius such a flake loses per
    /// second, how faint the flakes a preview added still are, and whether new ones appear
    /// anywhere (1) or come from above (0).
    pub supply: [f32; 4],
    /// The share of its opacity a flake loses in front of a window, so that the window can be read.
    pub veil: f32,
    /// Balls in the user's hand or in flight. The hosts draw them in front of the cat.
    pub held_balls: u32,
    /// Bit i: the window at `rect[i]` catches snow, so it takes some from the edges behind it.
    pub catching: u32,
    /// How round the floor's pile ends beside the Dock: 0 without one at the bottom, 1 once it is up.
    pub floor_round: f32,
    /// How many times as large as in her rig the cat is, and so are her prints.
    pub cat_size: f32,
    /// 1 once she has another size: the prints on the ground were measured by the one before.
    pub forget_prints: u32,
    pub _pad: [u32; 2],
}

/// Ambient snow height cap in points, matching `max_height` in snow.wgsl.
pub(crate) fn max_height(slot: usize) -> f32 {
    if slot == 0 { 22.0 } else { 12.0 }
}

/// The runs of neighbouring balls whose bit is set in `mask`, in drawing order.
pub fn ball_runs(count: u32, mask: u32) -> impl Iterator<Item = Range<usize>> {
    const { assert!(BALLS < u32::BITS as usize) };
    let mut rest = mask & ((1 << count.min(BALLS as u32)) - 1);
    std::iter::from_fn(move || {
        let start = rest.trailing_zeros();
        let len = (rest.checked_shr(start)?).trailing_ones();
        rest &= !(((1 << len) - 1) << start);
        Some(start as usize..(start + len) as usize)
    })
}

/// Whether any surface slot currently carries an extra packed-snow draw bound.
pub fn has_heap(params: &Params) -> bool {
    params.heap.as_flattened().iter().any(|&h| h > 0.0)
}

impl Params {
    pub fn has_paw_prints(&self) -> bool {
        self.paw_prints[0][1] > 0.0
    }
}

/// The shader reports scooped height in units of a standard-width column.
pub fn scooped_area(units: u32) -> f64 {
    f64::from(units) / FIXED * f64::from(COL_W)
}

/// Translucent pixels (alpha 1..=254) in a run of 8-bit 4-channel pixels with alpha last, and how
/// many of them have a colour byte above alpha.
pub fn premultiplied_check(pixels: &[u8]) -> (u64, u64) {
    let (mut translucent, mut over) = (0, 0);
    for px in pixels.chunks_exact(4).filter(|px| px[3] > 0 && px[3] < 255) {
        translucent += 1;
        over += u64::from(px[0].max(px[1]).max(px[2]) > px[3]);
    }
    (translucent, over)
}

/// A window's pile as one screen keeps it: the window, its slot, and when it last caught snow
/// there, in seconds on a clock every screen shares.
pub type Pile = (u32, usize, f64);

/// How piles follow windows from screen to screen. A window on this screen without a pile here
/// takes the pile another screen caught for it most recently; a pile kept here for a window that
/// has caught snow on another screen since is let go. `visible` are the windows on this screen,
/// `others` the other screens' piles by screen. Returns the piles to adopt, as window, screen and
/// slot, and the windows to let go.
pub fn trade(
    mine: &[Pile],
    visible: &[u32],
    others: &[(usize, &[Pile])],
) -> (Vec<(u32, usize, usize)>, Vec<u32>) {
    let latest = |id: u32| {
        others
            .iter()
            .flat_map(|&(screen, piles)| {
                piles
                    .iter()
                    .filter(move |p| p.0 == id)
                    .map(move |p| (screen, p.1, p.2))
            })
            .max_by(|a, b| a.2.total_cmp(&b.2))
    };
    let adopt = visible
        .iter()
        .filter(|&&id| !mine.iter().any(|p| p.0 == id))
        .filter_map(|&id| latest(id).map(|(screen, slot, _)| (id, screen, slot)))
        .collect();
    let release = mine
        .iter()
        .filter(|p| !visible.contains(&p.0))
        .filter(|p| latest(p.0).is_some_and(|(_, _, t)| t > p.2))
        .map(|p| p.0)
        .collect();
    (adopt, release)
}

/// One screen's snow on the CPU side: time and which window owns each accumulation slot.
#[derive(Clone, Copy)]
struct Owner {
    id: u32,
    /// Frame the window last caught snow; held slots give way oldest first.
    live_at: u64,
}

pub struct Snow {
    params: Params,
    foot_progress: f32,
    frame: u64,
    elapsed: f64,
    crystal_time: f64,
    owners: [Option<Owner>; SLOTS],
    density: Density,
    flow: density::Flow,
    previewing: bool,
    power_scale: f32,
    wind: Wind,
    reduce_motion: bool,
    /// Windows that float over the others and catch no snow.
    panels: Vec<u32>,
    /// Last step's mask rectangles by window.
    masks: Vec<(u32, [f32; 4])>,
    /// Sole owner of the current drag fade, including its hold and release.
    fade_window: Option<u32>,
    last_move: f64,
    motion: [Motion; SLOTS],
    /// Throws seen in readings between frames, for the next step.
    pending: [Option<Throw>; SLOTS],
    ring: Ring,
    /// Until when a clump may be flying.
    debris_until: f64,
    /// The Dock and the gap under it, as last set. A Dock gone for now keeps its pile, like a
    /// window.
    dock: Option<Rect>,
    slide: dock::Slide,
    placement: [Placement; SLOTS],
    /// Each slot's surface when its window last caught snow: where its pile spills from.
    shown: [Surface; SLOTS],
    /// Windows gone for a reason that spills their pile even if it was kept for a while.
    spilling: Vec<u32>,
    /// Windows whose pile another screen takes over or hands over, for the next step, and the
    /// slots the taken piles got in the last one.
    adopting: Vec<(u32, f32)>,
    handing: Vec<u32>,
    adopted: Vec<(u32, usize)>,
    /// The pointer's latest reading and the one its path starts from: when, and where.
    pointer: Option<(f64, [f64; 2])>,
    pointer_last: Option<(f64, [f64; 2])>,
    gather: gather::Gather,
    /// What takes clicks in the frame at hand.
    places: Places,
    clean: bool,
    /// Window slots that may hold snow, including held and adopted piles.
    piled: u32,
    snowman_style: SnowmanStyle,
    shatter: shatter::ShatterState,
    /// Monotonic counter bumped whenever the CPU mutates `params.heap`, and the latest generation
    /// per slot so stale async GPU peak readbacks cannot shrink newer deposits or adoptions.
    heap_gen: u64,
    heap_slot_gen: [u64; SLOTS],
    /// Cat footfalls waiting to be resolved onto live surface slots in `step`.
    pending_paws: cat::PawPrints,
}

fn corner_profile(radius: f32) -> [f32; 4] {
    if !radius.is_finite() || radius <= 0.0 {
        return [0.0; 4];
    }
    let taper = radius * std::f32::consts::FRAC_1_SQRT_2;
    [radius, radius - taper, taper.recip(), radius * radius]
}

impl Snow {
    pub fn new(width: f32, height: f32, density: Density, fps: f32) -> Self {
        let mut params = Params::zeroed();
        params.screen = [width, height];
        params.dt = 1.0 / fps;
        params.seed = 0x5eed;
        params.deposit = 0.12;
        params.reach = REACH;
        params.cat_size = 1.;
        params.gather_slot = SLOTS as u32;
        params.plow_slot = SLOTS as u32;
        params.tire_slot = SLOTS as u32;
        params.surface[0] = Surface {
            y: height,
            ..Surface::with_width(width)
        };
        let mut snow = Self {
            params,
            foot_progress: 1.,
            frame: 0,
            elapsed: 0.0,
            crystal_time: 0.0,
            owners: [None; SLOTS],
            density,
            flow: density::Flow::new(density.flakes, density.front_alpha),
            previewing: false,
            power_scale: 1.0,
            wind: WINDS[DEFAULT_WIND].1,
            reduce_motion: false,
            panels: Vec::new(),
            masks: Vec::new(),
            fade_window: None,
            last_move: f64::NEG_INFINITY,
            motion: Default::default(),
            pending: [None; SLOTS],
            ring: Ring::default(),
            debris_until: f64::NEG_INFINITY,
            dock: None,
            slide: dock::Slide::default(),
            placement: [Placement::default(); SLOTS],
            shown: [Surface::default(); SLOTS],
            spilling: Vec::new(),
            adopting: Vec::new(),
            handing: Vec::new(),
            adopted: Vec::new(),
            pointer: None,
            pointer_last: None,
            gather: Default::default(),
            places: Places::default(),
            clean: false,
            piled: 0,
            snowman_style: SnowmanStyle::default(),
            shatter: shatter::ShatterState::default(),
            heap_gen: 0,
            heap_slot_gen: [0; SLOTS],
            pending_paws: cat::PawPrints::default(),
        };
        snow.set_window_corner_radius(10.0);
        snow.set_dock_glass([0.0; 3], 10.0);
        snow.set_flakes(FlakeMode::default(), FlakeSize::default());
        snow.apply();
        snow
    }

    /// Takes effect at once; flakes beyond a lowered count stop where they are, hidden.
    pub fn set_density(&mut self, density: Density) {
        self.density = density;
        self.flow = density::Flow::new(self.flakes(), density.front_alpha);
        self.apply();
    }

    /// Lets the snow get heavier or lighter the way it does outside. Only a preview shows its
    /// density at once, and gives way at once.
    pub fn follow(&mut self, weather: &Weather) {
        let preview = weather.preview || self.previewing;
        self.previewing = weather.preview;
        self.density = weather.density;
        self.wind = weather.wind;
        self.flow
            .ease(self.flakes(), self.density.front_alpha, preview);
        self.apply();
    }

    pub fn set_wind(&mut self, wind: Wind) {
        self.wind = wind;
        self.apply();
    }

    pub fn set_flakes(&mut self, mode: FlakeMode, size: FlakeSize) {
        self.params.crystal_mode = match mode {
            FlakeMode::Natural => 0,
            FlakeMode::Subtle => 1,
            FlakeMode::Rich => 2,
        };
        self.params.crystal_scale = match size {
            FlakeSize::Small => 1.0,
            FlakeSize::Medium => 1.28,
        };
    }

    /// Lets `percent` of the falling snow show in front of windows.
    pub fn set_window_snow(&mut self, percent: u8) {
        self.params.veil = 1.0 - f32::from(percent.min(100)) / 100.0;
    }

    pub fn set_fps(&mut self, fps: f32) {
        self.params.dt = 1.0 / fps;
    }

    /// A platform estimate shared by snow contact, occlusion and the visible pile.
    pub fn set_window_corner_radius(&mut self, radius: f32) {
        self.params.window_corner = corner_profile(radius);
    }

    /// The Dock's glass has round corners and stands off the sides of its rectangle: `gaps` are on
    /// its left, on its right and below. Its snow follows it, and what is behind it shows past it.
    pub fn set_dock_glass(&mut self, gaps: [f32; 3], radius: f32) {
        let [left, right, below] = gaps;
        self.params.dock_corner = corner_profile(radius);
        self.params.dock_glass = [left, right, below, radius];
    }

    pub fn set_power_scale(&mut self, scale: f32) {
        self.power_scale = scale.clamp(0.0, 1.0);
        self.set_density(self.density);
    }

    /// Lets the snow thin out or build up to the scale, as `follow` does.
    pub fn ease_power_scale(&mut self, scale: f32) {
        self.power_scale = scale.clamp(0.0, 1.0);
        self.flow
            .ease(self.flakes(), self.density.front_alpha, false);
        self.apply();
    }

    /// How many flakes the density asks for.
    fn flakes(&self) -> u32 {
        if self.power_scale <= 0.0 || self.density.flakes == 0 {
            return 0;
        }
        ((self.density.flakes as f32 * self.power_scale).round() as u32)
            .clamp(1, MAX_PARTICLES as u32)
    }

    /// The flakes that keep falling. More may be in the air while the snow gets lighter.
    pub fn falling(&self) -> u32 {
        self.flow.supply().round() as u32
    }

    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.reduce_motion = reduce;
        self.apply();
    }

    pub fn set_snowman_style(&mut self, style: SnowmanStyle) {
        self.snowman_style = style;
    }

    /// Per-frame shatter GPU payloads. Empty (`is_empty() == true`) whenever idle.
    pub fn shatter_frame(&self) -> shatter::ShatterFrame<'_> {
        self.shatter.frame()
    }

    pub fn has_active_shatter(&self) -> bool {
        self.shatter.has_active_bursts()
    }

    pub fn shatter_deposited_area(&self) -> f64 {
        self.shatter.cumulative_deposited_area()
    }

    pub fn shatter_accessory_count(&self) -> usize {
        self.shatter.accessory_count()
    }

    pub fn shatter_settled_accessory_count(&self) -> usize {
        self.shatter.settled_accessory_count()
    }

    fn apply(&mut self) {
        let (wind, front) = if self.reduce_motion {
            let calm = WINDS[DEFAULT_WIND].1;
            let wind = Wind {
                swirl: self.wind.swirl.min(calm.swirl) * REDUCED_WIND,
                drift: self.wind.drift.min(calm.drift) * REDUCED_WIND,
            };
            (wind, REDUCED_FRONT)
        } else {
            (self.wind, 1.0)
        };
        let p = &mut self.params;
        p.count = self.flow.count();
        p.supply = self.flow.uniform();
        p.front_share = self.density.front_share * front * self.power_scale;
        p.front_alpha = self.flow.front_alpha();
        p.crystal_accents = u32::from(p.front_share > 0. && !self.reduce_motion);
        (p.wind, p.drift) = (wind.swirl, wind.drift);
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Generation of the most recent CPU mutation to `params.heap` (deposit, adopt or clear).
    pub fn heap_generation(&self) -> u64 {
        self.heap_gen
    }

    #[doc(hidden)]
    pub fn set_clock_for_test(&mut self, seconds: f64) {
        self.elapsed = seconds;
        self.crystal_time = seconds;
    }

    /// Updates `params.heap` from an async GPU readback of per-slot peak fixed-point heights.
    /// Slots mutated on the CPU after `generation` was submitted are left alone.
    pub fn apply_peaks(&mut self, peaks: &[u32; SLOTS], generation: u64) {
        let p = &mut self.params;
        for (slot, &units) in peaks.iter().enumerate() {
            if generation < self.heap_slot_gen[slot] {
                continue;
            }
            let bound = &mut p.heap[slot / 4][slot % 4];
            if *bound == 0.0 {
                continue;
            }
            let cap = max_height(slot);
            let peak = units as f32 / FIXED as f32;
            *bound = if peak > cap + HEAP_THRESHOLD {
                (peak - cap + HEAP_CUSHION).min(p.screen[1])
            } else {
                0.0
            };
        }
    }

    /// The Dock and the gap under it, in this screen's coordinates. It stands in front of every
    /// window and catches snow that falls past them.
    pub fn set_dock(&mut self, dock: Option<Rect>) {
        self.dock = dock;
    }

    pub fn dock(&self) -> Option<Rect> {
        self.dock
    }

    /// Keeps windows clean: their piles fall once, and they catch no snow until it is turned off.
    /// A window away when it is turned on drops its pile on coming back.
    pub fn set_clean_windows(&mut self, on: bool) {
        self.clean = on;
    }

    /// Spills window `id`'s pile at the next step if the window is gone by then, though its pile
    /// was kept since it left the screen: the window was found minimised only after it left.
    pub fn spill(&mut self, id: u32) {
        self.spilling.push(id);
    }

    /// Window `id`, if it gets a slot at the next step, keeps what is in it: its pile is being
    /// copied there from another screen. `adopted` then says which slot.
    pub fn adopt(&mut self, id: u32) {
        self.adopting.push((id, 0.));
    }

    /// The pile adopted for window `id` is up to `height` above the ambient snow after all.
    pub(crate) fn raise(&mut self, id: u32, height: f32) {
        let Some(&(_, slot)) = self.adopted.iter().find(|(window, _)| *window == id) else {
            return;
        };
        let bound = &mut self.params.heap[slot / 4][slot % 4];
        if height > *bound {
            *bound = height;
            self.heap_gen += 1;
            self.heap_slot_gen[slot] = self.heap_gen;
        }
    }

    /// Windows given a slot at the last step whose pile was adopted, with the slot.
    pub fn adopted(&self) -> &[(u32, usize)] {
        &self.adopted
    }

    /// Lets window `id` go without spilling at the next step unless it is on screen here: its
    /// pile lives on another screen now.
    pub fn hand_over(&mut self, id: u32) {
        self.handing.push(id);
    }

    /// The windows that own a slot here: id, slot, and whether it caught snow at the last step.
    pub fn piles(&self) -> impl Iterator<Item = (u32, usize, bool)> + '_ {
        let last = self.frame.wrapping_sub(1);
        (1..DOCK).filter_map(move |s| self.owners[s].map(|o| (o.id, s, o.live_at == last)))
    }

    /// Where the pointer is, in this screen's coordinates, read at `seen` seconds. Moving through a
    /// pile, it sweeps the snow off.
    pub fn set_pointer(&mut self, seen: f64, at: [f64; 2]) {
        self.pointer = Some((seen, at));
    }

    /// Where the pointer is, unless that is another screen.
    pub(crate) fn pointer_here(&self) -> Option<[f64; 2]> {
        let screen = self.params.screen.map(f64::from);
        self.pointer
            .map(|(_, at)| at)
            .filter(|&at| gather::on_screen(at, screen))
    }

    /// The pointer sweeps nothing until it is set again: it is carrying an object.
    pub fn hide_pointer(&mut self) {
        (self.pointer, self.pointer_last) = (None, None);
        self.gather.cancel();
    }

    /// The desktop objects' balls to draw, and where one rolled along the floor since the last
    /// frame. Clears any previous path on the Dock.
    pub fn set_objects(&mut self, balls: impl Iterator<Item = Ball>, scoop: Option<[f64; 2]>) {
        let p = &mut self.params;
        p.ball_count = 0;
        let mut lower = None;
        for (i, b) in balls.take(BALLS).enumerate() {
            p.balls[i] = [b.x as f32, b.center_y() as f32, b.r as f32, b.spin as f32];
            let [rx, ry] = b.axes();
            p.ball_shape[i] = [rx, ry, b.contact(), b.seed()].map(|v| v as f32);
            p.ball_seams[i] = [0.; 4];
            if let Some([down, up, width]) = lower.and_then(|prev| b.seam_below(prev)) {
                p.ball_seams[i - 1][..2].copy_from_slice(&[up as f32, width as f32]);
                p.ball_seams[i][2..].copy_from_slice(&[down as f32, width as f32]);
            }
            lower = Some(b);
            p.ball_count += 1;
        }
        p.scoop = scoop.unwrap_or_default().map(|x| x as f32);
        p.dock_scoop = [0.0; 2];
        p.scoop_radii = [0.; 2];
        p.scoop_limit = 0;
        p.clump = [0.; 4];
        p.grooves = [[0.; 4]; GROOVES];
        p.held_balls = 0;
        self.set_foreground(0, false);
    }

    /// Set after the ball list, since splitting a stack changes its draw indices.
    pub fn set_foreground(&mut self, balls: u32, tree: bool) {
        const { assert!(BALLS <= u32::BITS as usize) };
        self.params.foreground_balls = balls;
        self.params.stand_flags = u32::from(tree);
    }

    /// Whose snow the tree and the Cozy Box stand in. Set after the foreground.
    pub fn set_over_dock(&mut self, [tree, cozy_box]: [bool; 2]) {
        self.params.stand_flags |= u32::from(tree) << 1 | u32::from(cozy_box) << 2;
    }

    pub fn set_scoop_radii(&mut self, radii: [f64; 2]) {
        self.params.scoop_radii = radii.map(|r| r as f32);
    }

    /// Set after `set_objects` if a ball also rolled on the Dock this frame.
    pub fn set_dock_scoop(&mut self, scoop: Option<[f64; 2]>) {
        self.params.dock_scoop = scoop.unwrap_or_default().map(|x| x as f32);
    }

    fn path_slot([from, to]: [f32; 2], on_dock: bool) -> u32 {
        if !from.is_finite() || !to.is_finite() || from >= to {
            SLOTS as u32
        } else if on_dock {
            DOCK as u32
        } else {
            0
        }
    }

    pub fn transition(&self, previous: Option<Stage>, next: Option<Stage>) -> Option<Stage> {
        if self.reduce_motion {
            return None;
        }
        match previous {
            Some(stage) => stage.follow(next, self.params.dt, self.dock, self.params.screen),
            None => next,
        }
    }

    /// The blade, loose snow and vehicle must use the same entrance mask.
    pub fn set_plow_frame(&mut self, frame: Option<&effects_core::plow::Frame>) {
        let on_dock = frame.is_some_and(|f| f.on_dock);
        self.set_plow(frame.and_then(|f| f.sweep), on_dock);
        self.set_tire(frame.and_then(|f| f.tire), on_dock);
        if frame.is_some_and(|f| f.stage.is_some()) {
            self.params.plow_flags |= PLOW_FIRS;
        }
    }

    /// The path of the lowered tip this frame, from left to right in screen points.
    pub fn set_plow(&mut self, path: Option<[f32; 2]>, on_dock: bool) {
        let p = &mut self.params;
        let next = path.unwrap_or_default();
        let slot = Self::path_slot(next, on_dock);
        let reset = slot != p.plow_slot || (p.plow[1] - next[0]).abs() > 0.001;
        p.plow_flags = u32::from(reset && slot < SLOTS as u32)
            | (u32::from(self.reduce_motion) << 1)
            | (u32::from(on_dock) << 2);
        p.plow = next;
        p.plow_slot = slot;
    }

    /// Advance the rear tire independently of the blade, including the raised exit pose.
    pub fn set_tire(&mut self, path: Option<[f32; 2]>, on_dock: bool) {
        let p = &mut self.params;
        p.tire = path.unwrap_or_default();
        p.tire_slot = Self::path_slot(p.tire, on_dock);
        if p.tire_slot < SLOTS as u32 {
            p.track_mask |= 1 << p.tire_slot;
        }
    }

    /// A landing transfers weight once, even if the visitor then stands still.
    pub fn set_visit(&mut self, frame: Option<&effects_core::visit::Frame>) {
        let p = &mut self.params;
        let Some(frame) = frame else {
            p.foot_load = 0.;
            p.boots = [0.; 4];
            self.foot_progress = 1.;
            return;
        };
        let slot = if frame.on_dock { DOCK } else { 0 };
        let [left, right, weight] = frame.support;
        if p.boots[3] != (slot + 1) as f32 {
            self.foot_progress = 1.;
        }
        p.boots = [left, right, weight, (slot + 1) as f32];
        if let Some(x) = frame.footprint {
            p.foot_x = x;
            self.foot_progress = 0.;
            p.track_mask |= (1 << slot) | (1 << (SLOTS + slot));
        }
    }

    /// Queue cat footfalls for the upcoming `step`, resolved against live surface slots.
    pub fn set_paw_prints(&mut self, prints: impl IntoIterator<Item = cat::PawPrint>) {
        self.pending_paws.clear();
        for print in prints {
            self.pending_paws.push(print);
        }
    }

    /// The windows that float over the others, for the next steps: they hide the snow behind them
    /// and catch none.
    pub fn set_panels(&mut self, panels: &[u32]) {
        panels.clone_into(&mut self.panels);
    }

    /// Advances one frame. `windows` are front to back, in this screen's coordinates; `held` are
    /// windows that still exist off screen. A window keeps its slot and pile while it is in
    /// either; a newly assigned slot starts empty, and a held one is given up only when a visible
    /// window needs it. A window that closes on screen drops its pile from where it was.
    pub fn step(&mut self, windows: &[Window], held: &[u32]) -> &Params {
        self.advance(windows, held, true)
    }

    /// Like `step`, but only the drag readings in `trail` can shake snow loose. The window
    /// list may include the motion of the whole desktop.
    pub fn step_tracked(&mut self, windows: &[Window], held: &[u32], trail: &[Window]) -> &Params {
        self.track(trail);
        self.advance(windows, held, false)
    }

    fn advance(&mut self, windows: &[Window], held: &[u32], track_list: bool) -> &Params {
        let frame = self.frame;
        self.frame += 1;
        let now = self.elapsed;
        if self.flow.step(self.params.dt) {
            self.apply();
        }
        if now >= self.debris_until {
            self.ring = Ring::default();
        }
        let p = &mut self.params;
        p.time = now.rem_euclid(CLOCK_PERIOD) as f32;
        self.elapsed += f64::from(p.dt);
        // Freeze the last angle, including when Reduce Motion arrives during a cancelled frame.
        if frame != 0 && !self.reduce_motion {
            self.crystal_time += f64::from(p.dt);
        }
        p.crystal_time = self.crystal_time.rem_euclid(CLOCK_PERIOD) as f32;
        p.foot_load = 0.;
        if self.foot_progress < 1. {
            // Integrate the same 100 ms contact pulse even across a frame-rate change.
            const CONTACT: f32 = 0.1;
            let pulse = |t: f32| t * t * (3. - 2. * t);
            let start = self.foot_progress;
            self.foot_progress = (start + p.dt / CONTACT).min(1.);
            p.foot_load = pulse(self.foot_progress) - pulse(start);
        }
        let catching: Vec<&Window> = windows
            .iter()
            .filter(|w| catches_snow(&w.frame) && !self.panels.contains(&w.id))
            .take(DOCK - 1)
            .collect();
        let mut spill = 0;
        for s in 1..DOCK {
            let Some(o) = self.owners[s] else { continue };
            // A window that starts to float drops its pile as if it had closed.
            let floats = self.panels.contains(&o.id);
            if !floats && windows.iter().any(|w| w.id == o.id) {
                continue;
            }
            let handed = self.handing.contains(&o.id);
            if !floats && !handed && held.contains(&o.id) {
                continue;
            }
            if !handed && (o.live_at + 1 == frame || self.spilling.contains(&o.id)) {
                spill |= self.piled & (1 << s);
            }
            self.owners[s] = None;
            self.piled &= !(1 << s);
        }
        self.spilling.clear();
        self.handing.clear();
        self.adopted.clear();
        let last = p.surface;
        p.surface[1..].fill(Surface::default());
        for s in (1..DOCK).filter(|&s| spill & 1 << s != 0) {
            p.surface[s] = Surface {
                shift: 0,
                had: 0,
                ..self.shown[s]
            };
            p.surface[s].throw(SPILL, [0.0; 2], &mut self.ring);
        }
        let mut clear = 0;
        let mut order = 0;
        let mut fell = false;
        let dock = self
            .dock
            .or_else(|| self.slide.sinking(f64::from(p.screen[1])));
        if let Some(d) = dock {
            if self.placement[DOCK].at.is_none() {
                clear |= 1 << DOCK;
            }
            let [left, right, ..] = p.dock_glass;
            p.surface[DOCK] = Surface {
                x0: d.x as f32 + left,
                y: d.y as f32,
                ..Surface::with_width(d.width as f32 - left - right)
            };
            if let Some((shift, had)) = self.placement[DOCK].place(d.x, &p.surface[DOCK]) {
                fell |= p.surface[DOCK].resize(shift, had, &mut self.ring);
            }
            p.rect[0] = [d.x as f32, d.y as f32, d.width as f32, d.height as f32];
            order = 1;
        }
        p.floor_round = dock::floor_round(dock, p.screen[1]);
        p.catching = 0;
        let mut masks = Vec::with_capacity(windows.len().min(RECTS));
        let mut next = catching.iter().peekable();
        // The other windows share what the catching ones leave, from the front.
        const { assert!(DOCK <= RECTS && RECTS <= u32::BITS as usize) };
        let mut spare = RECTS - order as usize - catching.len();
        for w in windows {
            let catches = next.next_if(|c| std::ptr::eq(**c, w)).is_some();
            if !catches {
                if spare == 0 {
                    continue;
                }
                spare -= 1;
            }
            // A closing window can still own the last slot for its spill this frame.
            // The new window already occludes the desktop, even before it gets a pile.
            let f = w.frame;
            let window_order = order;
            p.rect[order as usize] = [f.x as f32, f.y as f32, f.width as f32, f.height as f32];
            masks.push((w.id, p.rect[order as usize]));
            order += 1;
            if !catches {
                continue;
            }
            p.catching |= 1 << window_order;
            let owned = self
                .owners
                .iter()
                .position(|o| o.is_some_and(|o| o.id == w.id));
            let slot = match owned {
                Some(slot) => slot,
                None => {
                    let held_slot = (1..DOCK)
                        .filter(|&s| {
                            self.owners[s].is_some_and(|o| !catching.iter().any(|c| c.id == o.id))
                        })
                        .min_by_key(|&s| self.owners[s].map(|o| o.live_at));
                    let free = (1..DOCK).find(|&s| self.owners[s].is_none() && spill & 1 << s == 0);
                    let Some(slot) = free.or(held_slot) else {
                        continue;
                    };
                    if let Some(&(_, height)) = self.adopting.iter().find(|(id, _)| *id == w.id) {
                        p.heap[slot / 4][slot % 4] = height;
                        self.heap_gen += 1;
                        self.heap_slot_gen[slot] = self.heap_gen;
                        self.adopted.push((w.id, slot));
                        self.piled |= 1 << slot;
                    } else {
                        clear |= 1 << slot;
                        self.piled &= !(1 << slot);
                    }
                    slot
                }
            };
            self.owners[slot] = Some(Owner {
                id: w.id,
                live_at: frame,
            });
            p.surface[slot] = Surface {
                x0: f.x as f32,
                y: f.y as f32,
                order: window_order,
                ..Surface::with_width(f.width as f32)
            };
            let empty = self.piled & 1 << slot == 0;
            if self.clean && empty {
                continue;
            }
            if owned.is_none() || empty {
                self.motion[slot] = Motion::default();
                self.pending[slot] = None;
                self.placement[slot] = Placement::default();
                self.piled |= 1 << slot;
            }
            let now = self.motion[slot].sample(w, track_list);
            let mut dropped = false;
            if let Some((shift, had)) = self.placement[slot].place(f.x, &p.surface[slot]) {
                dropped = p.surface[slot].resize(shift, had, &mut self.ring);
            }
            fell |= dropped;
            // What falls off a resized pile uses this frame's clumps; a throw waits a frame, and
            // a slide for both.
            let throw = self.pending[slot].take().or(now);
            if dropped {
                self.pending[slot] = throw;
            } else if let Some(throw) = throw {
                let (shed, vel) = tear(throw, self.reduce_motion);
                if shed > 0.0 {
                    p.surface[slot].throw(shed, vel, &mut self.ring);
                }
            }
            let surf = &mut p.surface[slot];
            if surf.had == 0 && surf.shed == 0.0 {
                let (columns, speed) = self.motion[slot].slid(surf.col_w);
                if columns != 0 {
                    // What slides off an end falls at the snow's speed.
                    surf.vel = [speed as f32, 0.0];
                    surf.resize(-columns, surf.columns(), &mut self.ring);
                    fell = true;
                }
            }
            if self.clean && surf.had == 0 {
                self.piled &= !(1 << slot);
                if surf.shed == 0.0 {
                    surf.throw(SPILL, [0.0; 2], &mut self.ring);
                } else {
                    // Thrown in this very frame, it has its clumps.
                    (surf.shed, surf.vel) = (SPILL, [0.0; 2]);
                }
            }
            self.shown[slot] = p.surface[slot];
        }
        self.adopting.clear();
        p.rects = order;
        p.surface[0].order = order;
        p.clear_mask = clear;
        for &(_, slot) in &self.adopted {
            p.clear_mask |= (p.track_mask & (1 << slot)) << SLOTS;
        }
        let mut reset = clear;
        while reset != 0 {
            let i = reset.trailing_zeros() as usize;
            p.heap[i / 4][i % 4] = 0.;
            self.heap_gen += 1;
            self.heap_slot_gen[i] = self.heap_gen;
            reset &= reset - 1;
        }
        p.clean_mask = if self.clean { WINDOW_SLOTS } else { 0 };
        let dock_gone = dock.is_none() && self.placement[DOCK].at.is_some();
        p.hold_mask = (1..DOCK)
            .filter(|&s| self.owners[s].is_some_and(|o| o.live_at != frame))
            .fold(u32::from(dock_gone) << DOCK, |mask, s| mask | 1 << s);
        p.cat_contact = self.pending_paws.contact;
        p.paw_prints = [[0.0; 4]; 4];
        let mut paw_out = 0usize;
        let blocked = p.clear_mask | p.hold_mask | p.clean_mask;
        for print in self.pending_paws.take() {
            if !print.x.is_finite() || paw_out >= p.paw_prints.len() {
                continue;
            }
            let slot = match print.slot {
                cat::PawSlot::Floor => Some(0),
                cat::PawSlot::Dock => self.dock.map(|_| DOCK),
                cat::PawSlot::Window(id) => (1..DOCK)
                    .find(|&s| self.owners[s].is_some_and(|o| o.id == id && o.live_at == frame)),
            };
            let Some(slot) = slot else { continue };
            if blocked & (1 << slot) != 0 || p.surface[slot].width <= 0.0 {
                continue;
            }
            let (pressure, radius) = match print.shape {
                cat::Impression::Paw { near } => (f32::from(near), 0.),
                cat::Impression::Rest { depth, radius }
                    if depth.is_finite() && radius.is_finite() && depth > 0. && radius > 0. =>
                {
                    (depth, radius)
                }
                _ => continue,
            };
            p.paw_prints[paw_out] = [print.x, (slot + 1) as f32, pressure, radius];
            p.track_mask |= 1 << slot;
            paw_out += 1;
        }
        if let Some(s) = p.surface.get(p.plow_slot as usize)
            && (s.width == 0.0 || p.plow[1] <= s.x0 || p.plow[0] >= s.x0 + s.width + BLADE_RUNOUT)
        {
            p.plow_slot = SLOTS as u32;
            // Reject the cut without changing the edge treatment of the pass.
            p.plow_flags = if p.plow_flags & PLOW_FIRS != 0 {
                p.plow_flags & !1
            } else {
                0
            };
        }
        let pointer_sweep = self.sweep(&last);
        let p = &mut self.params;
        if fell || p.sweep_mask != 0 || p.surface.iter().any(|s| s.shed > 0.0) {
            // A clump first ages in the next frame, and takes one more where its age rounds down.
            self.debris_until = self.elapsed + f64::from(DEBRIS_LIFE + p.dt);
        }
        p.debris = self.ring.used;
        self.fade(&masks, now);
        self.masks = masks;
        if !self.shatter.is_idle() {
            let p = &mut self.params;
            self.shatter.step(
                p,
                self.frame,
                &self.owners,
                self.clean,
                pointer_sweep,
                last != p.surface || clear != 0,
            );
            if let Some(deposits) = self.shatter.frame().deposits {
                for item in &deposits.items[..deposits.count as usize] {
                    let slot = item.slot as usize;
                    let surf = p.surface[slot];
                    let area = item.units as f32 * surf.col_w / FIXED as f32;
                    let peak = 1.18 * area / item.radius.min(surf.width * 0.5).max(1.);
                    let bound = &mut p.heap[slot / 4][slot % 4];
                    *bound = (*bound + peak).min(p.screen[1]);
                    self.heap_gen += 1;
                    self.heap_slot_gen[slot] = self.heap_gen;
                }
            }
        } else if !self.shatter.frame().is_empty() {
            self.shatter.clear_frame_buffers();
        }
        &self.params
    }

    /// Lets the pointer sweep the piles along its path since the last reading. Only surfaces that
    /// stayed put and throw nothing this frame are swept, each with clumps for its swept columns.
    fn sweep(&mut self, last: &[Surface; SLOTS]) -> Option<([f64; 2], [f64; 2])> {
        let p = &mut self.params;
        p.sweep_mask = 0;
        if self.gather.waiting_for_clump() {
            return None;
        }
        let (Some((t0, a)), Some((t1, b))) = (self.pointer_last, self.pointer) else {
            self.pointer_last = self.pointer;
            return None;
        };
        let d = [b[0] - a[0], b[1] - a[1]];
        let moved = d[0].hypot(d[1]);
        let span = t1 - t0;
        if span > PAUSE || (span > 0.0 && a == b) {
            self.pointer_last = self.pointer;
        }
        // A slow pointer's path grows over several frames, so that it sweeps at any frame rate.
        if span <= 0.0 || span > PAUSE || moved < STIR {
            return None;
        }
        self.pointer_last = self.pointer;
        let screen = p.screen.map(f64::from);
        if ![a, b].iter().any(|&at| gather::on_screen(at, screen)) {
            return None;
        }
        let calm = if self.reduce_motion {
            REDUCED_TEAR
        } else {
            1.0
        };
        let k = (SWEEP_MAX * span / moved).min(1.0) * f64::from(calm) / span;
        p.sweep = [a[0], a[1], b[0], b[1]].map(|v| v as f32);
        p.sweep_vel = [d[0] * k, d[1].min(0.0) * k].map(|v| v as f32);
        let reach = f64::from(REACH);
        let (left, right) = (a[0].min(b[0]) - reach, a[0].max(b[0]) + reach);
        let unsettled = p.clear_mask | p.hold_mask | p.clean_mask;
        let mut mask = 0;
        for (s, (surf, was)) in p.surface.iter_mut().zip(last).enumerate() {
            if s == p.gather_slot as usize && p.return_units == 0
                || self.gather.quiet && (s == 0 || s == DOCK)
            {
                continue;
            }
            let busy = unsettled & 1 << s != 0
                || surf.shed > 0.0
                || surf.had != 0
                || (surf.x0, surf.y, surf.width) != (was.x0, was.y, was.width);
            let y = f64::from(surf.y);
            let limit = f64::from(max_height(s)) + f64::from(p.heap[s / 4][s % 4]);
            // The pointer reaches a pile only from above the surface's edge.
            if surf.width == 0.0 || busy || a[1].min(b[1]) > y || a[1].max(b[1]) + reach < y - limit
            {
                continue;
            }
            // A column more each side, since the shader rounds on its own.
            let x0 = f64::from(surf.x0);
            let column = |x: f64| ((x - x0) * f64::from(surf.inv_col_w)).floor() as i32;
            let start = (column(left) - 1).max(0);
            let end = (column(right) + 1).min(surf.columns() - 1);
            if start > end {
                continue;
            }
            surf.debris = Ring::before(self.ring.take(end - start + 1), start);
            mask |= 1 << s;
        }
        p.sweep_mask = mask;
        Some((a, b))
    }

    /// Takes readings of windows made between frames, in this screen's coordinates, so that a
    /// throw does not depend on the frame rate. Readings already seen are skipped.
    pub fn track(&mut self, readings: &[Window]) {
        if self.clean {
            return;
        }
        for w in readings {
            let owned = self
                .owners
                .iter()
                .position(|o| o.is_some_and(|o| o.id == w.id));
            if let Some(slot) = owned
                && let Some(throw) = self.motion[slot].sample(w, true)
            {
                self.pending[slot] = Some(throw);
            }
        }
    }

    fn fade(&mut self, masks: &[(u32, [f32; 4])], now: f64) {
        let p = &mut self.params;
        let moved = masks.iter().filter_map(|&(id, new)| {
            let &(_, old) = self.masks.iter().find(|m| m.0 == id && m.1 != new)?;
            let shift = (new[0] - old[0]).abs().max((new[1] - old[1]).abs());
            let region = grow(union(old, new), FADE_MARGIN.max(2.0 * shift));
            Some((Some(id), region))
        });
        if let Some((owner, region)) = moved.reduce(|(_, a), (_, b)| (None, union(a, b))) {
            self.fade_window = owner;
            p.fade_rect = region;
            self.last_move = now;
        }
        p.fade = if now - self.last_move < f64::from(FADE_HOLD) {
            (p.fade + p.dt / FADE_IN).min(1.0)
        } else {
            (p.fade - p.dt / FADE_OUT).max(0.0)
        };
        if p.fade == 0.0 {
            self.fade_window = None;
        }
    }
}

/// Snow leaving a window: its velocity relative to the window, and on screen.
#[derive(Clone, Copy, Debug)]
struct Throw {
    slip: [f64; 2],
    vel: [f64; 2],
}

/// A window's recent frames, to tell when it stops short, brakes hard or turns back.
#[derive(Default)]
struct Motion {
    /// When each frame was read, oldest first.
    track: VecDeque<(f64, Rect)>,
    /// When the window reached where it is, and whether that stop has been handled.
    arrived: f64,
    stopped: bool,
    /// One jolt throws once: nothing throws before this.
    calm_until: f64,
    /// The snow's speed across the screen and unapplied slide in points.
    snow: f64,
    slid: f64,
}

impl Motion {
    /// Takes a reading of the window; returns the snow it throws, if any.
    fn sample(&mut self, w: &Window, track: bool) -> Option<Throw> {
        let (seen, frame) = (w.seen, w.frame);
        let size = |r: Rect| (r.width, r.height);
        let previous = self.track.back().map(|&(t, _)| t);
        match self.track.back() {
            Some(&(t, _)) if seen <= t => return None,
            Some(&(t, last)) if track && seen - t <= GAP && size(last) == size(frame) => {
                if (last.x, last.y) != (frame.x, frame.y) {
                    self.arrived = seen;
                    self.stopped = false;
                }
            }
            // A passive reading still lets a previous slide coast to a stop.
            _ => {
                self.track.clear();
                self.arrived = seen;
                self.stopped = true;
            }
        }
        self.track.push_back((seen, frame));
        // Half a second covers the measurements below at any frame rate.
        while self.track.front().is_some_and(|&(t, _)| t < seen - 0.5) {
            self.track.pop_front();
        }
        // The snow stops sliding well within half a second.
        self.slide(previous.map_or(0.0, |t| (seen - t).min(0.5)));
        let stop = !self.stopped && seen - self.arrived >= STILL;
        self.stopped |= stop;
        if seen < self.calm_until {
            return None;
        }
        let throw = if stop { self.stop() } else { self.jolt(seen) }?;
        self.calm_until = seen + 2.0 * SPAN;
        Some(throw)
    }

    /// Lets the snow slide for the `dt` seconds up to the newest reading: it closes the gap to the
    /// window's speed then at `GRIP`, until it moves with the window. Worked out exactly over the
    /// readings, so the frame rate does not change it.
    fn slide(&mut self, dt: f64) {
        let window = self.speed().unwrap_or(0.0);
        let gap = window - self.snow;
        if gap == 0.0 {
            return;
        }
        let closing = (gap.abs() / GRIP).min(dt);
        let change = gap.signum() * GRIP * closing;
        self.snow = if closing < dt {
            window
        } else {
            self.snow + change
        };
        // It slides only while it lags by more than `STICK`, the lag shrinking at `GRIP`.
        let over = gap.abs() - STICK;
        if over > 0.0 {
            let t = (over / GRIP).min(dt);
            self.slid -= gap.signum() * (over - 0.5 * GRIP * t) * t;
        }
    }

    /// The window's speed across the screen at the newest reading, fitted over the last
    /// `SLIDE_SPAN`; none until the readings cover `SPAN`.
    fn speed(&self) -> Option<f64> {
        let &(end, _) = self.track.back()?;
        let recent: Vec<(f64, f64)> = self
            .track
            .iter()
            .filter(|s| s.0 >= end - SLIDE_SPAN)
            .map(|&(t, r)| (t, r.x))
            .collect();
        if end - recent[0].0 < SPAN {
            return None;
        }
        let n = recent.len() as f64;
        let (t, x) = recent
            .iter()
            .fold((0.0, 0.0), |(a, b), &(t, x)| (a + t / n, b + x / n));
        let (num, den) = recent.iter().fold((0.0, 0.0), |(a, b), &(u, y)| {
            (a + (u - t) * (y - x), b + (u - t) * (u - t))
        });
        Some(num / den)
    }

    /// The whole columns the snow has slid since the last call, toward the window's right, and its
    /// speed.
    fn slid(&mut self, col_w: f32) -> (i32, f64) {
        let col_w = f64::from(col_w);
        let columns = (self.slid / col_w).trunc();
        self.slid -= columns * col_w;
        (columns as i32, self.snow)
    }

    /// The snow's speed as the window came to rest.
    fn stop(&self) -> Option<Throw> {
        let on_the_way = self.track.iter().rev().find(|s| s.0 < self.arrived)?.0;
        let (t0, t1, v) = self.velocity(on_the_way)?;
        // An average lags a window that slows down by itself: carry the trend from the span
        // before to the end, and throw no faster than the average.
        let left = self.velocity(t0).map_or(1.0, |(s0, _, u)| {
            let k = (t1 - t0) / (t1 - s0);
            let end = [v[0] + (v[0] - u[0]) * k, v[1] + (v[1] - u[1]) * k];
            dot(end, v) / dot(v, v)
        });
        let vel = v.map(|c| c * left.clamp(0.0, 1.0));
        Some(Throw { slip: vel, vel })
    }

    /// The snow's speed if the window just turned back or braked hard.
    fn jolt(&self, seen: f64) -> Option<Throw> {
        let (s0, _, before) = self.velocity(seen - SPAN)?;
        let (_, _, after) = self.velocity(seen)?;
        let speed2 = dot(before, before);
        if speed2 == 0.0 {
            return None;
        }
        // Speeds along the way, as shares of the speed before.
        let kept = dot(before, after) / speed2;
        let braked = kept < KEEP
            && self.velocity(s0).is_some_and(|(_, _, earlier)| {
                let foretold = 2.0 - dot(earlier, before) / speed2;
                foretold - kept >= SUDDEN
            });
        (kept < -TURN || braked).then_some(Throw {
            slip: [before[0] - after[0], before[1] - after[1]],
            vel: before,
        })
    }

    /// Average velocity over at least `SPAN`, up to the newest reading no later than `end`, and
    /// the span's start and end.
    fn velocity(&self, end: f64) -> Option<(f64, f64, [f64; 2])> {
        let &(t1, b) = self.track.iter().rev().find(|s| s.0 <= end)?;
        let &(t0, a) = self.track.iter().rev().find(|s| s.0 <= t1 - SPAN)?;
        Some((t0, t1, [(b.x - a.x) / (t1 - t0), (b.y - a.y) / (t1 - t0)]))
    }
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// The share of a pile thrown, and the snow's velocity.
fn tear(throw: Throw, reduce_motion: bool) -> (f32, [f32; 2]) {
    // Snow moving down against the window stays on it.
    let (slip, vel) = (throw.slip, throw.vel);
    let share = ((slip[0].hypot(slip[1].min(0.0)) - FLING) / (FLING_FULL - FLING)).clamp(0.0, 1.0);
    let calm = if reduce_motion { REDUCED_TEAR } else { 1.0 };
    (
        TEAR_MAX * share as f32 * calm,
        [vel[0] as f32 * calm, vel[1].min(0.0) as f32 * calm],
    )
}

fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    let right = (a[0] + a[2]).max(b[0] + b[2]);
    let bottom = (a[1] + a[3]).max(b[1] + b[3]);
    [x, y, right - x, bottom - y]
}

fn grow(r: [f32; 4], by: f32) -> [f32; 4] {
    [r[0] - by, r[1] - by, r[2] + 2.0 * by, r[3] + 2.0 * by]
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::DENSITIES;

    fn window(id: u32, x: f64) -> Window {
        Window {
            id,
            frame: Rect::new(x, 100.0, 400.0, 300.0),
            seen: 0.0,
        }
    }

    fn sized_window(x: f64, width: f64) -> Window {
        let mut w = window(7, x);
        w.frame.width = width;
        w
    }

    /// The window's top-left follows `path`, which the window server updates at 60 Hz and reports
    /// in whole points. Polls read it at `polls`; each frame at `fps` takes the readings made
    /// since the last one. Returns the window's surface every frame.
    fn drag(
        snow: &mut Snow,
        polls: &[f64],
        fps: f64,
        path: impl Fn(f64) -> (f64, f64),
    ) -> Vec<Surface> {
        let read = |t: f64| {
            let (x, y) = path((t * 60.0).floor() / 60.0);
            let frame = Rect::new(x.round(), y.round(), 400.0, 300.0);
            Window {
                id: 7,
                frame,
                seen: t,
            }
        };
        let end = polls.last().unwrap() + 0.1;
        let mut next = 0;
        (0..)
            .map(|k| polls[0] + k as f64 / fps)
            .take_while(|&t| t <= end)
            .map(|t| {
                let first = next;
                while next < polls.len() && polls[next] <= t {
                    next += 1;
                }
                let between: Vec<Window> = polls[first..next].iter().map(|&p| read(p)).collect();
                snow.step_tracked(&[read(polls[next - 1])], &[], &between)
                    .surface[1]
            })
            .collect()
    }

    /// Readings during a press and just after, from 1 s on for `secs`: the window alone every
    /// 16 ms, every sixth time the full list.
    fn polls(secs: f64) -> Vec<f64> {
        polls_from(1.0, secs)
    }

    fn polls_from(start: f64, secs: f64) -> Vec<f64> {
        let gaps = [0.017, 0.017, 0.018, 0.017, 0.017, 0.02];
        let mut t = start;
        let mut readings = vec![t];
        for gap in gaps.iter().cycle() {
            t += gap;
            if t >= 1.0 + secs {
                return readings;
            }
            readings.push(t);
        }
        unreachable!()
    }

    const RATES: [f64; 3] = [15.0, 30.0, 60.0];

    fn snow() -> Snow {
        Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0)
    }

    fn throws(surfaces: &[Surface]) -> Vec<Surface> {
        surfaces.iter().filter(|s| s.shed > 0.0).copied().collect()
    }

    /// Throws at each frame rate for a window following `path` from 1 s on for `secs`.
    fn thrown(secs: f64, path: impl Fn(f64) -> (f64, f64) + Copy) -> Vec<Vec<Surface>> {
        RATES
            .iter()
            .map(|&fps| throws(&drag(&mut snow(), &polls(secs), fps, path)))
            .collect()
    }

    /// A hand's aimed move: `distance` points in `secs` seconds, starting and ending at rest.
    fn aimed(distance: f64, secs: f64) -> impl Fn(f64) -> (f64, f64) + Copy {
        move |t: f64| {
            let s = ((t - 1.0) / secs).clamp(0.0, 1.0);
            (
                distance * s * s * s * (10.0 - 15.0 * s + 6.0 * s * s),
                100.0,
            )
        }
    }

    /// Columns the pile slides by at each frame rate, frame by frame, for a window following `path`
    /// from 1 s on for `secs`; positive toward the window's left.
    fn slides(secs: f64, path: impl Fn(f64) -> (f64, f64) + Copy) -> Vec<Vec<i32>> {
        RATES
            .iter()
            .map(|&fps| {
                // Pressed a moment before it moves, as a hand does.
                drag(&mut snow(), &polls_from(0.8, secs), fps, path)
                    .iter()
                    .map(|s| s.shift)
                    .collect()
            })
            .collect()
    }

    /// A drag that speeds up at `accel` for half a second and keeps on.
    fn ramp(accel: f64) -> impl Fn(f64) -> (f64, f64) + Copy {
        move |t: f64| {
            let s = (t - 1.0).clamp(0.0, 0.5);
            (
                0.5 * accel * s * s + 0.5 * accel * (t - 1.5).max(0.0),
                100.0,
            )
        }
    }

    #[test]
    fn a_steady_hand_carries_the_pile_without_sliding() {
        let gentle = slides(1.5, aimed(300.0, 1.0));
        let steady = slides(1.5, ramp(3000.0));
        assert!(
            gentle.iter().chain(&steady).flatten().all(|&c| c == 0),
            "{gentle:?} {steady:?}"
        );
        // Yanked to 3000 pt/s, the snow slides, then rides along: at 50 pt a step of the window
        // server's updates it still creeps back a little.
        for (fps, s) in RATES
            .iter()
            .zip(slides(1.5, |t| (3000.0 * (t - 1.0).max(0.0), 100.0)))
        {
            let (all, rest) = (s.iter().sum::<i32>(), &s[s.len() - (0.7 * fps) as usize..]);
            assert!(rest.iter().sum::<i32>() * 10 < all, "{s:?}");
        }
    }

    #[test]
    fn a_window_jerked_away_slides_its_snow_back_smoothly() {
        let s = slides(1.0, |t| (1200.0 * (t - 1.0).max(0.0), 100.0));
        let totals: Vec<i32> = s.iter().map(|s| s.iter().sum()).collect();
        println!(
            "columns slid back at 15, 30 and 60 fps: {totals:?}; at 60 fps {:?}",
            s[2]
        );
        assert!(
            totals
                .iter()
                .all(|&t| (25..=60).contains(&t) && (t - totals[0]).abs() <= 1)
        );
        // The slide grows from nothing and is over once the snow moves with the window.
        assert!(s[2].iter().all(|&c| (0..=8).contains(&c)), "{:?}", s[2]);
        for (fps, s) in RATES.iter().zip(&s) {
            assert!(s[s.len() - (0.4 * fps) as usize..].iter().all(|&c| c == 0));
        }
    }

    #[test]
    fn new_clean_windows_never_start_clumps_for_empty_slots() {
        let mut snow = snow();
        snow.set_clean_windows(true);
        let w = window(1, 100.0);
        snow.set_pointer(0.0, [200.0, 98.0]);
        let p = snow.step(&[w], &[]);
        assert_eq!((p.clear_mask, p.surface[1].shed, p.debris), (0b10, 0.0, 0));
        snow.set_pointer(0.1, [220.0, 98.0]);
        assert_eq!(snow.step(&[w], &[]).debris, 0, "nothing to sweep");
        assert_eq!(snow.step(&[], &[]).debris, 0, "closed while clean");
        assert_eq!(snow.step(&[window(2, 100.0)], &[]).debris, 0);
        assert_eq!(snow.ring.next, 0);
    }

    #[test]
    fn a_clean_slot_spills_an_incoming_pile_once() {
        let mut snow = snow();
        snow.set_clean_windows(true);
        snow.step(&[window(1, 100.0)], &[]);
        snow.hand_over(1);
        snow.adopt(2);
        let w = window(2, 100.0);
        let p = snow.step(&[w], &[]);
        assert_eq!((p.clear_mask, p.surface[1].shed), (0, SPILL));
        assert_eq!(p.debris, 200);
        assert_eq!(snow.step(&[w], &[]).surface[1].shed, 0.0);
    }

    #[test]
    fn windows_kept_clean_drop_their_piles_once_and_catch_nothing() {
        let mut snow = snow();
        let windows = [window(1, 100.0), window(2, 600.0)];
        let shed = |p: &Params| [1, 2].map(|s| p.surface[s].shed);
        snow.step(&windows, &[]);
        snow.set_clean_windows(true);
        let p = *snow.step(&windows, &[]);
        assert_eq!((shed(&p), p.clean_mask & 0b110), ([SPILL; 2], 0b110));
        assert_eq!(
            p.clean_mask & (1 | 1 << DOCK),
            0,
            "the bottom and the Dock still catch"
        );
        snow.set_clean_windows(true);
        let p = *snow.step(&windows, &[]);
        assert_eq!((shed(&p), p.clean_mask), ([0.0; 2], WINDOW_SLOTS));
        assert_eq!(p.rects, 2, "they still hide the snow behind them");
        snow.set_clean_windows(false);
        assert_eq!(snow.step(&windows, &[]).clean_mask, 0);
    }

    #[test]
    fn a_window_away_when_kept_clean_drops_its_pile_on_coming_back() {
        let mut snow = snow();
        let (a, b) = (window(1, 100.0), window(2, 600.0));
        snow.step(&[a, b], &[]);
        // Set every frame, as the render thread does.
        for _ in 0..3 {
            snow.set_clean_windows(true);
            snow.step(&[a], &[2]);
        }
        snow.set_clean_windows(true);
        let p = *snow.step(&[a, b], &[]);
        let slot = snow.piles().find(|p| p.0 == 2).unwrap().1;
        assert_eq!(p.surface[slot].shed, SPILL);
    }

    #[test]
    fn a_quick_aimed_move_slides_the_pile_back_then_forward() {
        // The commonest quick move: provisional, pinned so that tuning on screen changes it on purpose.
        for s in slides(1.0, aimed(300.0, 0.3)) {
            let back: i32 = s.iter().filter(|&&c| c > 0).sum();
            let forward: i32 = s.iter().filter(|&&c| c < 0).sum();
            assert!(
                (45..=70).contains(&back) && (-25..=-8).contains(&forward),
                "{s:?}"
            );
        }
    }

    #[test]
    fn a_window_stopped_short_slides_its_snow_forward_and_still_throws() {
        let path = |t: f64| (1200.0 * (t - 1.0).clamp(0.0, 0.3), 100.0);
        for s in slides(0.8, path) {
            let back: i32 = s.iter().filter(|&&c| c > 0).sum();
            let forward: i32 = s.iter().filter(|&&c| c < 0).sum();
            assert!(back > 10 && forward < -3, "{s:?}");
        }
        assert!(thrown(0.8, path).iter().all(|t| t.len() == 1));
    }

    #[test]
    fn a_fast_drag_that_eases_to_a_stop_throws_nothing() {
        // From rest straight to 1500 pt/s for half a second, then easing out over 0.3 s.
        let path = |t: f64| {
            let s = (t - 1.0).max(0.0);
            let ease = ((s - 0.5) / 0.3).clamp(0.0, 1.0);
            (
                1500.0 * s.min(0.5) + 150.0 * (1.0 - (1.0 - ease).powi(3)),
                100.0,
            )
        };
        assert!(thrown(1.5, path).iter().all(Vec::is_empty));
        // At 50 pt a step of the window server's updates, without coming to rest.
        let fast = thrown(0.6, |t| (3000.0 * (t - 1.0), 100.0));
        assert!(fast.iter().all(Vec::is_empty), "{fast:?}");
    }

    #[test]
    fn aimed_moves_come_to_rest_without_throwing() {
        // Quicker hops, 0.2 s and under, still throw.
        for (distance, secs) in [(300.0, 0.3), (400.0, 0.4), (800.0, 0.6), (600.0, 0.25)] {
            let t = thrown(1.0, aimed(distance, secs));
            assert!(
                t.iter().all(Vec::is_empty),
                "{distance} pt in {secs} s: {t:?}"
            );
        }
    }

    #[test]
    fn a_sudden_stop_throws_part_of_the_pile_forward_once() {
        for t in thrown(0.8, |t| (1200.0 * (t - 1.0).min(0.3), 100.0)) {
            assert_eq!(t.len(), 1, "{t:?}");
            let s = t[0];
            assert!(s.shed > 0.0 && s.shed <= TEAR_MAX);
            assert!(
                (s.vel[0] - 1200.0).abs() < 400.0 && s.vel[1] == 0.0,
                "{s:?}"
            );
        }
    }

    #[test]
    fn braking_hard_throws_the_snow_forward() {
        // From 1500 pt/s down to 200 at 1.3 s, and on.
        let path = |t: f64| {
            let s = t - 1.0;
            (1500.0 * s.min(0.3) + 200.0 * (s - 0.3).max(0.0), 100.0)
        };
        for t in thrown(0.8, path) {
            assert_eq!(t.len(), 1, "{t:?}");
            assert!((t[0].vel[0] - 1500.0).abs() < 450.0, "{t:?}");
        }
    }

    #[test]
    fn snow_is_thrown_up_but_not_down() {
        for t in thrown(0.8, |t| (0.0, 600.0 - 1500.0 * (t - 1.0).min(0.3))) {
            assert!(t.len() == 1 && t[0].vel[1] < -1000.0, "{t:?}");
        }
        let lowered = thrown(0.8, |t| (0.0, 100.0 + 1500.0 * (t - 1.0).min(0.3)));
        assert!(lowered.iter().all(Vec::is_empty), "{lowered:?}");
    }

    #[test]
    fn shaking_throws_snow_at_the_turns_and_swaying_does_not() {
        use std::f64::consts::TAU;
        for t in thrown(1.0, |t| {
            (500.0 + 120.0 * (TAU * 4.0 * (t - 1.0)).sin(), 100.0)
        }) {
            assert!(t.len() >= 4, "{} throws", t.len());
            assert!(t.iter().any(|s| s.vel[0] > 0.0) && t.iter().any(|s| s.vel[0] < 0.0));
        }
        let swayed = thrown(2.0, |t| {
            (500.0 + 100.0 * (TAU * 0.5 * (t - 1.0)).sin(), 100.0)
        });
        assert!(swayed.iter().all(Vec::is_empty));
    }

    #[test]
    fn a_desktop_slide_moves_every_window_but_only_a_drag_can_shake_snow_loose() {
        let mut snow = snow();
        let mut trail = Vec::new();
        // Measured while switching desktops. A second window is dragged at the same speed.
        let path = [
            (0, 105.),
            (137, 14.),
            (187, -167.),
            (265, -348.),
            (320, -439.),
        ];
        for (ms, x) in path {
            let seen = f64::from(ms) / 1000.;
            let moved = Window {
                seen,
                ..sized_window(x, 500.)
            };
            let dragged = Window { id: 8, ..moved };
            trail.push(dragged);
            let p = snow.step_tracked(&[moved, dragged], &[], &trail);
            let s = p.surface[1];
            assert_eq!((s.shed, s.had, s.shift), (0., 0, 0), "at {ms} ms");
            if ms == 265 {
                assert_ne!(p.surface[2].shift, 0);
            }
        }
        snow.step_tracked(&[], &[7, 8], &trail);
        let back = Window {
            seen: 1.5,
            ..sized_window(105., 500.)
        };
        let p = snow.step_tracked(&[back], &[8], &trail);
        assert_eq!(
            (p.clear_mask, p.surface[1].shed, p.surface[1].had),
            (0, 0., 0)
        );
        assert_eq!(snow.piles().next(), Some((7, 1, true)));
    }

    #[test]
    fn jumps_returns_and_resizes_throw_nothing() {
        let mut snow = snow();
        let at = |x: f64, y: f64, width: f64, seen: f64| Window {
            id: 7,
            frame: Rect::new(x, y, width, 300.0),
            seen,
        };
        // Polls between presses are 100 ms apart; a keyboard move lands between two of them.
        for w in [
            at(0.0, 100.0, 400.0, 1.0),
            at(600.0, 100.0, 400.0, 1.1),
            at(600.0, 100.0, 400.0, 1.2),
        ] {
            assert_eq!(snow.step(&[w], &[]).surface[1].shed, 0.0);
        }
        // Off screen for a while, then back somewhere else.
        snow.step(&[], &[7]);
        for w in [at(100.0, 300.0, 400.0, 5.0), at(100.0, 300.0, 400.0, 5.016)] {
            assert_eq!(snow.step(&[w], &[]).surface[1].shed, 0.0);
        }
        // Dragging the left edge fast, then letting go.
        for t in polls(0.5) {
            let s = 1200.0 * (t - 1.0).min(0.2);
            let p = *snow.step(&[at(100.0 - s, 300.0, 400.0 + s, 5.0 + t)], &[]);
            assert_eq!(p.surface[1].shed, 0.0);
        }
    }

    #[test]
    fn reduce_motion_throws_less_snow_less_far() {
        let stop = |reduce| {
            let mut snow = snow();
            snow.set_reduce_motion(reduce);
            let path = |t: f64| (1500.0 * (t - 1.0).min(0.3), 100.0);
            throws(&drag(&mut snow, &polls(0.8), 30.0, path))[0]
        };
        let (full, reduced) = (stop(false), stop(true));
        assert!(reduced.shed > 0.0 && reduced.shed <= full.shed * 0.5 + 1e-6);
        assert!(reduced.vel[0] < full.vel[0] * 0.5);
    }

    #[test]
    fn clumps_run_only_while_one_may_fly() {
        let mut snow = snow();
        drag(&mut snow, &polls(0.8), 30.0, |t| {
            (1200.0 * (t - 1.0).min(0.3), 100.0)
        });
        let first = snow.params().debris;
        assert!((200..1000).contains(&first), "{first}");
        // Off screen from here on, so that its pile does not drop as from a closed window.
        for _ in 0..(DEBRIS_LIFE * 30.0) as usize + 2 {
            snow.step(&[], &[7]);
        }
        assert_eq!(snow.params().debris, 0);
        // Closed, it drops its pile as the first clumps again.
        snow.step(&[window(9, 0.0)], &[7]);
        let p = snow.step(&[], &[7]);
        assert_eq!((p.surface[2].shed, p.surface[2].debris), (SPILL, 0));
        assert_eq!(p.debris, 200);
    }

    #[test]
    fn clumps_run_until_the_last_one_has_aged_out() {
        for fps in [7.5, 15.0, 24.0, 30.0, 50.0, 60.0, 120.0] {
            let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, fps);
            snow.step(&[window(7, 100.0)], &[]);
            assert_eq!(snow.step(&[], &[]).debris, 200);
            // As the shader adds it up, from the frame after the fall on.
            let (mut age, mut more) = (0.0f32, 0);
            loop {
                let p = snow.step(&[], &[]);
                if p.debris == 0 {
                    break;
                }
                more += u32::from(age >= DEBRIS_LIFE);
                age += p.dt;
            }
            assert!(age >= DEBRIS_LIFE && more <= 1, "{fps} fps: {age}, {more}");
        }
    }

    /// The clumps that the shader's `relax` may write this frame for torn piles and for those that
    /// changed width.
    fn clumps(surfaces: &[Surface]) -> Vec<u32> {
        let mut all = Vec::new();
        for s in surfaces.iter().filter(|s| s.width > 0.0) {
            let n = s.columns();
            let torn = (0..n).filter(|_| s.shed > 0.0);
            let past = (0..s.had as i32).filter_map(|c| match c - s.shift {
                at if at < 0 => Some(c),
                at if at >= n => Some(s.shift.max(0) + at - n),
                _ => None,
            });
            all.extend(
                torn.chain(past)
                    .map(|c| (s.debris + c as u32) % DEBRIS as u32),
            );
        }
        all.sort_unstable();
        all
    }

    #[test]
    fn piles_that_fall_together_never_share_a_clump() {
        let count = DOCK as u32 - 1;
        // As wide as a pile can tell its columns apart, and moved as in `drag`.
        let windows = |t: f64| -> Vec<Window> {
            let x = (1500.0 * (t - 1.0).clamp(0.0, 0.3)).round();
            (1..=count)
                .map(|id| Window {
                    id,
                    frame: Rect::new(x, 100.0 * f64::from(id), 2048.0, 90.0),
                    seen: t,
                })
                .collect()
        };
        let all: Vec<u32> = (0..count * COLS as u32).collect();
        // They are cleaned in the frame `clean`, which may be the one that throws them.
        let run = |clean: usize| {
            let mut snow = Snow::new(2560.0, 1600.0, DENSITIES[1].1, 30.0);
            (0..45)
                .map(|k| {
                    let now = windows(0.5 + k as f64 / 30.0);
                    snow.track(&now);
                    if k == clean {
                        snow.set_clean_windows(true);
                    }
                    *snow.step(&now, &[])
                })
                .collect::<Vec<Params>>()
        };
        let thrown = run(usize::MAX);
        let thrown = thrown
            .iter()
            .position(|p| p.surface[1].shed > 0.0)
            .expect("they stop short");
        for clean in [2, thrown] {
            let p = &run(clean)[clean];
            assert!(p.surface[1..DOCK].iter().all(|s| s.shed == SPILL));
            let made = clumps(&p.surface);
            assert!(made.windows(2).all(|n| n[0] < n[1]), "shared at {clean}");
            assert_eq!(made.len(), all.len());
            assert!(made.iter().all(|&n| n < p.debris), "not run at {clean}");
        }
    }

    #[test]
    fn a_pile_takes_the_clumps_it_may_write_and_no_more() {
        const FIRST: u32 = DEBRIS as u32 - 7;
        for columns in [1, 100, 1023, 1024] {
            for had in [0, 1, 100, 1024] {
                for shift in (-2100..=1100).step_by(25).chain([-1, 0, 1]) {
                    let mut surface = Surface::with_width(columns as f32 * COL_W);
                    let mut ring = Ring {
                        next: FIRST,
                        used: 0,
                    };
                    let falls = surface.resize(shift, had, &mut ring);
                    let made = clumps(&[surface]);
                    let mut taken: Vec<u32> = (0..ring.used)
                        .map(|n| (FIRST + n) % DEBRIS as u32)
                        .collect();
                    taken.sort_unstable();
                    assert_eq!(made, taken, "{columns} {had} {shift}");
                    assert_eq!(falls, !made.is_empty());
                }
            }
        }
    }

    #[test]
    fn a_window_closed_right_after_a_throw_drops_new_clumps() {
        let mut snow = snow();
        let mut last = None;
        for k in 0..60 {
            let t = 0.5 + f64::from(k) / 30.0;
            let w = Window {
                seen: t,
                ..window(7, (1500.0 * (t - 1.0).clamp(0.0, 0.3)).round())
            };
            snow.track(&[w]);
            let s = snow.step(&[w], &[]).surface[1];
            if s.shed > 0.0 {
                last = Some(s);
                break;
            }
        }
        let thrown = last.expect("it stops short");
        let next = snow.ring.next;
        let s = snow.step(&[], &[]).surface[1];
        assert_eq!((s.shed, s.debris), (SPILL, next));
        assert_ne!(s.debris, thrown.debris);
    }

    #[test]
    fn far_flakes_fade_around_a_moving_window_and_return_once_it_stops() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        snow.step(&[window(7, 0.0)], &[]);
        let p = *snow.step(&[window(7, 40.0)], &[]);
        assert!(p.fade > 0.0);
        let [x, y, w, h] = p.fade_rect;
        assert!(
            x < 0.0 && x + w > 440.0,
            "covers where the window was and is: {x} {w}"
        );
        assert!(y < 100.0 && y + h > 400.0);
        // Moving on: the region follows instead of growing.
        snow.step(&[window(7, 600.0)], &[]);
        let p = *snow.step(&[window(7, 640.0)], &[]);
        assert!(p.fade_rect[0] > 500.0, "{:?}", p.fade_rect);
        let mut stopped = p;
        for _ in 0..30 {
            stopped = *snow.step(&[window(7, 640.0)], &[]);
        }
        assert_eq!(stopped.fade, 0.0);
    }

    #[test]
    fn still_windows_fade_nothing() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        for _ in 0..3 {
            assert_eq!(snow.step(&[window(7, 0.0)], &[]).fade, 0.0);
        }
        // A window that appears or goes away does not move.
        assert_eq!(snow.step(&[window(9, 0.0)], &[]).fade, 0.0);
    }

    #[test]
    fn windows_keep_their_slot_and_new_slots_start_empty() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        let p = *snow.step(&[window(7, 0.0), window(9, 500.0)], &[]);
        assert_eq!(p.clear_mask, 0b110);
        assert_eq!((p.rects, p.surface[0].order), (2, 2));

        let p = *snow.step(&[window(9, 520.0)], &[]);
        assert_eq!(p.clear_mask, 0);
        assert_eq!(p.surface[1].shed, SPILL, "7 closed and drops its pile");
        assert_eq!((p.surface[2].x0, p.surface[2].order), (520.0, 0));

        let p = *snow.step(&[window(11, 0.0), window(9, 520.0)], &[]);
        assert_eq!(p.clear_mask, 0b10);
        assert_eq!(p.surface[2].order, 1);
    }

    #[test]
    fn changing_frame_rate_keeps_time_continuous() {
        let mut snow = snow();
        for (fps, start) in [(30, 0.0), (60, 1.0), (15, 2.0)] {
            snow.set_fps(fps as f32);
            assert_eq!(snow.params().dt, 1.0 / fps as f32);
            for frame in 0..fps {
                let p = snow.step(&[], &[]);
                let expected = start + frame as f32 / fps as f32;
                assert!((p.time - expected).abs() < 1e-6, "{} at {fps} fps", p.time);
            }
        }
    }

    #[test]
    fn crystal_changes_keep_the_snowfall_and_freeze_only_the_spin() {
        let mut snow = Snow::new(1440., 900., DENSITIES[1].1, 30.);
        let first = *snow.step(&[], &[]);
        assert_eq!(
            (
                first.crystal_mode,
                first.crystal_scale,
                first.crystal_accents
            ),
            (1, 1., 1)
        );
        snow.set_flakes(FlakeMode::Rich, FlakeSize::Medium);
        let rich = *snow.step(&[], &[]);
        assert_eq!((rich.crystal_mode, rich.crystal_scale), (2, 1.28));
        assert_eq!(
            (rich.count, rich.seed, rich.deposit),
            (first.count, first.seed, first.deposit)
        );
        assert!(rich.crystal_time > first.crystal_time);
        snow.set_reduce_motion(true);
        let still = *snow.step(&[], &[]);
        assert_eq!(still.crystal_time, rich.crystal_time);
        assert_eq!(still.crystal_accents, 0);
        snow.set_fps(60.);
        for _ in 0..60 {
            assert_eq!(snow.step(&[], &[]).crystal_time, still.crystal_time);
        }
        assert!(snow.params().time > still.time + 0.9);
        snow.set_reduce_motion(false);
        assert!((snow.step(&[], &[]).crystal_time - still.crystal_time - 1. / 60.).abs() < 1e-6);
    }

    #[test]
    fn very_light_is_sparse_and_hides_existing_foreground_flakes_immediately() {
        let mut snow = snow();
        let light = DENSITIES[1].1;
        snow.set_density(DENSITIES[0].1);
        let p = snow.params();
        assert_eq!(p.count, 140);
        assert_eq!(p.crystal_accents, 0);
        // Share controls new spawns, alpha also affects flakes still in flight.
        assert_eq!((p.front_share, p.front_alpha), (0., 0.));
        snow.set_power_scale(0.5);
        assert_eq!(snow.params().count, 70);
        snow.set_density(light);
        snow.set_power_scale(1.);
        let p = snow.params();
        assert_eq!(p.count, light.flakes);
        assert_eq!(
            (p.front_share, p.front_alpha),
            (light.front_share, light.front_alpha)
        );
    }

    fn sky(flakes: u32, preview: bool) -> Weather {
        let density = Density {
            flakes,
            ..DENSITIES[1].1
        };
        Weather {
            density,
            wind: WINDS[DEFAULT_WIND].1,
            presets: (1, DEFAULT_WIND),
            preview,
        }
    }

    #[test]
    fn snow_that_stops_first_thins_out_and_is_run_until_the_last_flake_is_down() {
        let mut snow = snow();
        let steady = *snow.params();
        snow.follow(&sky(0, false));
        let mut last = snow.falling();
        assert_eq!(last, 1500);
        for _ in 0..8 * 30 {
            let p = *snow.step(&[], &[]);
            assert_eq!(p.count, 1500, "flakes in the air go on falling");
            assert_eq!((p.supply[2], p.supply[3]), (0.0, 0.0));
            assert!(snow.falling() <= last && last - snow.falling() <= 8);
            last = snow.falling();
        }
        assert_eq!(last, 0);
        // The largest radius, 3.6 points, dwindles away in 72 seconds if it doesn't land.
        assert!(3.6 / snow.params().supply[1] < 80.0);
        for _ in 0..72 * 30 {
            assert_eq!(snow.step(&[], &[]).count, 1500);
        }
        for _ in 0..90 * 30 {
            snow.step(&[], &[]);
        }
        assert_eq!(snow.params().count, 0);

        snow.follow(&sky(1500, false));
        let first = *snow.step(&[], &[]);
        assert!((1..=10).contains(&first.count), "{}", first.count);
        for _ in 0..8 * 30 {
            snow.step(&[], &[]);
        }
        let p = snow.params();
        assert_eq!((p.count, p.supply[0]), (steady.count, steady.supply[0]));
        assert_eq!(p.front_alpha, steady.front_alpha);
    }

    #[test]
    fn slowly_changing_weather_is_followed_and_reached() {
        let mut snow = snow();
        for frame in 0..60 * 30 {
            snow.follow(&sky(1500 + frame, false));
            snow.step(&[], &[]);
        }
        assert!((3000..3299).contains(&snow.falling()), "{}", snow.falling());
        for _ in 0..8 * 30 {
            snow.step(&[], &[]);
        }
        assert_eq!(snow.falling(), 3299);
    }

    #[test]
    fn a_preview_of_the_density_on_its_way_shows_it_at_once() {
        for (from, to) in [(1500, 6000), (6000, 1500)] {
            let mut s = snow();
            for preview in [true, false] {
                s.follow(&sky(from, preview));
                s.step(&[], &[]);
            }
            for _ in 0..30 {
                s.follow(&sky(to, false));
                s.step(&[], &[]);
            }
            assert_ne!(s.falling(), to);
            for _ in 0..3 {
                s.follow(&sky(to, true));
                let p = *s.step(&[], &[]);
                assert_eq!((s.falling(), p.supply[3]), (to, 1.0));
            }
        }
    }

    #[test]
    fn a_preview_shows_its_density_at_once_and_gives_way_at_once() {
        let mut snow = snow();
        snow.follow(&sky(6000, true));
        let p = *snow.step(&[], &[]);
        assert_eq!((p.count, snow.falling()), (6000, 6000));
        assert!(p.supply[2] > 0.9 && p.supply[3] == 1.0, "{:?}", p.supply);
        for _ in 0..36 {
            snow.step(&[], &[]);
        }
        assert_eq!(snow.params().supply[2], 0.0);
        snow.follow(&sky(1500, false));
        let p = *snow.step(&[], &[]);
        assert_eq!((p.count, snow.falling()), (6000, 1500));
        assert!(3.6 / p.supply[1] < 1.5, "the extra flakes are gone soon");
        snow.follow(&sky(0, false));
        snow.step(&[], &[]);
        assert!(snow.falling() > 1400, "the next change takes its time");
    }

    #[test]
    fn a_preview_gives_way_as_fast_to_weather_that_keeps_changing() {
        let mut snow = snow();
        snow.follow(&sky(6000, true));
        for _ in 0..60 {
            snow.step(&[], &[]);
        }
        let mut radius = 3.6;
        for frame in 0..45 {
            snow.follow(&sky(1500 + frame, false));
            let p = snow.step(&[], &[]);
            radius -= p.supply[1] * p.dt;
        }
        assert!(
            radius <= 0.0,
            "a flake of the preview still measures {radius}"
        );
        for frame in 45..60 {
            snow.follow(&sky(1500 + frame, false));
            snow.step(&[], &[]);
        }
        assert!(
            snow.params().supply[1] < 0.1,
            "later ones finish their fall"
        );
    }

    #[test]
    fn unplugging_thins_the_snow_out_as_well() {
        let mut snow = snow();
        snow.ease_power_scale(0.5);
        snow.step(&[], &[]);
        assert!(snow.falling() > 1400 && snow.params().count == 1500);
        for _ in 0..8 * 30 {
            snow.step(&[], &[]);
        }
        assert_eq!(snow.falling(), 750);
    }

    #[test]
    fn power_saving_scales_the_current_density_and_foreground() {
        let mut snow = snow();
        assert_eq!(snow.params().count, 1500);
        snow.set_power_scale(0.5);
        assert_eq!(snow.params().count, 750);
        snow.set_density(DENSITIES[2].1);
        assert_eq!(snow.params().count, 1500);
        assert_eq!(snow.params().front_share, DENSITIES[2].1.front_share * 0.5);
        snow.set_reduce_motion(true);
        snow.set_power_scale(0.25);
        assert_eq!(snow.params().count, 750);
        assert_eq!(
            snow.params().front_share,
            DENSITIES[2].1.front_share * REDUCED_FRONT * 0.25
        );
        snow.set_power_scale(0.0);
        assert_eq!(snow.params().count, 0);
        snow.set_power_scale(1.0);
        assert_eq!(snow.params().count, 3000);
    }

    #[test]
    fn power_scale_is_bounded_and_keeps_a_flake_until_paused() {
        let mut snow = snow();
        for (scale, count) in [(-1.0, 0), (0.0001, 1), (0.005, 8), (2.0, 1500)] {
            snow.set_power_scale(scale);
            assert_eq!(snow.params().count, count);
        }
    }

    #[test]
    fn reduce_motion_survives_a_density_change() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        let calm = (snow.params().wind, snow.params().front_share);
        snow.set_reduce_motion(true);
        snow.set_density(DENSITIES[3].1);
        let p = *snow.params();
        assert_eq!(p.wind, calm.0 * REDUCED_WIND);
        assert_eq!(p.front_share, DENSITIES[3].1.front_share * REDUCED_FRONT);
        assert_eq!(p.count, DENSITIES[3].1.flakes);
        snow.set_reduce_motion(false);
        assert_eq!(snow.params().front_share, DENSITIES[3].1.front_share);
    }

    #[test]
    fn the_default_wind_is_the_old_one_and_reduce_motion_calms_a_blizzard() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        let p = *snow.params();
        // Before presets the wind was a swirl of 1.5 and a drift of six times that.
        assert_eq!((p.wind, p.drift), (1.5, 9.0));
        snow.set_wind(WINDS[3].1);
        assert_eq!(snow.params().drift, WINDS[3].1.drift);
        snow.set_reduce_motion(true);
        let p = *snow.params();
        assert_eq!((p.wind, p.drift), (1.5 * REDUCED_WIND, 9.0 * REDUCED_WIND));
        snow.set_wind(WINDS[0].1);
        assert_eq!(snow.params().drift, WINDS[0].1.drift * REDUCED_WIND);
    }

    #[test]
    fn a_window_that_stops_catching_leaves_no_stale_surface() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        snow.step(&[window(7, 0.0)], &[]);
        let shrunk = Window {
            id: 7,
            frame: Rect::new(0.0, 100.0, 100.0, 30.0),
            seen: 0.0,
        };
        let p = *snow.step(&[shrunk], &[]);
        assert_eq!(p.surface[1].width, 0.0, "still catching at its old size");
        assert_eq!(p.hold_mask, 0b10, "its pile waits for it to grow back");
    }

    #[test]
    fn hidden_windows_keep_their_pile_and_closed_ones_drop_it() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        snow.step(&[window(7, 0.0)], &[]);
        // Minimised, hidden or on another Space: off screen but still there.
        let p = *snow.step(&[], &[7]);
        assert_eq!(
            (p.hold_mask, p.clear_mask, p.surface[1].width),
            (0b10, 0, 0.0)
        );
        let p = *snow.step(&[window(7, 300.0)], &[]);
        assert_eq!((p.hold_mask, p.clear_mask, p.surface[1].x0), (0, 0, 300.0));
        // Closed: in neither list. Its pile drops from where it was, and the slot is free only
        // once it has.
        let p = *snow.step(&[window(9, 600.0)], &[]);
        assert_eq!(
            p.surface[1],
            Surface {
                x0: 300.0,
                y: 100.0,
                width: 400.0,
                order: 0,
                shed: SPILL,
                ..Surface::default()
            }
        );
        assert_eq!(
            (p.surface[2].x0, p.clear_mask, p.debris),
            (600.0, 0b100, 200)
        );
        let p = *snow.step(&[window(9, 600.0), window(11, 0.0)], &[]);
        assert_eq!((p.surface[1].shed, p.clear_mask), (0.0, 0b10));
        // Closed while off screen: its pile goes unseen.
        snow.step(&[window(9, 600.0)], &[11]);
        let p = *snow.step(&[window(9, 600.0)], &[]);
        assert_eq!(p.surface[1], Surface::default());
    }

    #[test]
    fn piles_follow_windows_between_screens() {
        // Window 7 caught snow on screen 1 until 10 s, then crossed to screen 2; window 8 is
        // hidden on both.
        let left: [Pile; 2] = [(7, 3, 10.0), (8, 4, 5.0)];
        let (adopt, release) = trade(&[(8, 1, 5.0)], &[7], &[(1, &left)]);
        assert_eq!((adopt, release), (vec![(7, 1, 3)], vec![]));
        // Straddling both, each screen keeps its own.
        let right: [Pile; 2] = [(7, 2, 10.5), (8, 1, 5.0)];
        assert_eq!(trade(&left, &[7], &[(2, &right)]), (vec![], vec![]));
        // Wholly on screen 2 now: screen 1 lets its copy go; hidden 8 stays.
        let (adopt, release) = trade(&[(7, 3, 10.4), (8, 4, 5.0)], &[], &[(2, &right)]);
        assert_eq!((adopt, release), (vec![], vec![7]));
        // A window seen nowhere else is left alone.
        assert_eq!(trade(&[], &[9], &[(2, &right)]), (vec![], vec![]));
        // With two other screens, the most recent pile wins.
        let older: [Pile; 1] = [(7, 6, 9.0)];
        let (adopt, _) = trade(&[], &[7], &[(1, &older), (2, &right)]);
        assert_eq!(adopt, [(7, 2, 2)]);
    }

    #[test]
    fn an_adopted_pile_is_kept_and_a_handed_one_goes_without_spilling() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        snow.adopt(7);
        let p = *snow.step(&[window(7, 0.0)], &[]);
        assert_eq!((p.clear_mask, snow.adopted()), (0, &[(7, 1)][..]));
        assert_eq!(snow.piles().collect::<Vec<_>>(), [(7, 1, true)]);
        let p = *snow.step(&[window(7, 0.0)], &[]);
        assert_eq!(snow.adopted(), &[]);
        assert_eq!(p.clear_mask, 0);
        // Gone at once to another screen: no spill, unlike a window that closed.
        snow.hand_over(7);
        let p = *snow.step(&[], &[]);
        assert_eq!((p.surface[1].shed, p.debris), (0.0, 0));
        assert_eq!(snow.piles().count(), 0);
        // Handing over a window still on screen here does nothing.
        snow.step(&[window(8, 0.0)], &[]);
        snow.hand_over(8);
        snow.step(&[window(8, 0.0)], &[]);
        assert_eq!(snow.piles().collect::<Vec<_>>(), [(8, 1, true)]);
    }

    #[test]
    fn a_window_found_minimised_after_it_left_spills_from_where_it_was() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        snow.step(&[window(7, 200.0)], &[]);
        snow.step(&[], &[7]);
        // Asked while it is still kept: nothing happens until it is let go.
        snow.spill(7);
        assert_eq!(snow.step(&[], &[7]).surface[1].shed, 0.0);
        snow.step(&[], &[7]);
        snow.spill(7);
        let p = *snow.step(&[], &[]);
        assert_eq!(
            (p.surface[1].x0, p.surface[1].width, p.surface[1].shed),
            (200.0, 400.0, SPILL)
        );
        // Let go without being asked, it goes unseen, as a window closed off screen.
        snow.step(&[window(8, 0.0)], &[]);
        snow.step(&[], &[8]);
        assert_eq!(snow.step(&[], &[]).surface[1], Surface::default());
    }

    #[test]
    fn held_slots_give_way_to_visible_windows() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        let all: Vec<Window> = (1..DOCK as u32).map(|id| window(id, 0.0)).collect();
        snow.step(&all, &[]);
        snow.step(&all[1..], &[1]);
        let mut shown = all[1..].to_vec();
        shown.push(window(99, 0.0));
        let p = *snow.step(&shown, &[1]);
        assert_eq!((p.rects, p.hold_mask, p.clear_mask), (14, 0, 0b10));
    }

    #[test]
    fn a_wide_floor_reserves_clumps_for_the_columns_under_the_pointer() {
        let mut snow = Snow::new(2560.0, 500.0, DENSITIES[1].1, 30.0);
        snow.set_pointer(0.0, [2504.0, 498.0]);
        snow.step(&[], &[]);
        snow.set_pointer(0.1, [2560.0, 498.0]);
        let p = snow.step(&[], &[]);
        // At 2.5 pt per column, x 2500 is column 1000. Reserve one extra on the left.
        assert_eq!(p.sweep_mask, 1);
        assert_eq!((p.surface[0].debris + 999) % DEBRIS as u32, 0);
        assert_eq!(snow.ring.next, 25);
    }

    #[test]
    fn a_wide_window_keeps_its_full_span_even_when_partly_off_screen() {
        let mut snow = snow();
        let w = sized_window(-1152.0, 2560.0);
        snow.set_pointer(0.0, [1352.0, 98.0]);
        let p = snow.step(&[w], &[]);
        let s = p.surface[1];
        assert_eq!((s.x0, s.width), (-1152.0, 2560.0));
        assert_eq!((s.col_w, s.inv_col_w, s.columns()), (2.5, 0.4, 1024));
        snow.set_pointer(0.1, [1408.0, 98.0]);
        let p = snow.step(&[w], &[]);
        assert_eq!(p.sweep_mask, 0b10);
        assert_eq!((p.surface[1].debris + 999) % DEBRIS as u32, 0);
        assert_eq!(snow.ring.next, 25);
    }

    #[test]
    fn a_wide_window_slides_the_same_distance_in_points() {
        let slide = |width| {
            let mut snow = snow();
            let mut moved = 0;
            for i in 0..=6 {
                let mut w = sized_window(-600.0 + 80.0 * f64::from(i), width);
                w.seen = f64::from(i) / 16.0;
                let s = snow.step(&[w], &[]).surface[1];
                moved += s.shift;
                assert_eq!(snow.ring.next, moved as u32);
            }
            moved
        };
        let ordinary = slide(2048.0);
        assert!(ordinary > 0);
        assert_eq!(slide(4096.0), ordinary / 2);
    }

    #[test]
    fn the_pointer_sweeps_still_piles_it_passes_from_above() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        let t = std::cell::Cell::new(0.0);
        let at = |snow: &mut Snow, x: f64, y: f64, windows: &[Window]| {
            snow.set_pointer(t.get(), [x, y]);
            t.set(t.get() + 1.0 / 30.0);
            *snow.step(windows, &[])
        };
        let still = [window(7, 100.0)];
        assert_eq!(
            at(&mut snow, 200.0, 96.0, &still).sweep_mask,
            0,
            "no path yet"
        );
        // Along the window's top: columns 196 to 224 less a column each side, from clump 0 on.
        let p = at(&mut snow, 220.0, 96.0, &still);
        assert_eq!((p.sweep_mask, p.sweep), (0b10, [200.0, 96.0, 220.0, 96.0]));
        assert!((p.sweep_vel[0] - 600.0).abs() < 1e-3 && p.sweep_vel[1] == 0.0);
        assert_eq!((p.surface[1].debris + 47) % DEBRIS as u32, 0);
        assert_eq!(p.debris, 17);
        let p = at(&mut snow, 400.0, 70.0, &still);
        assert_eq!(
            (p.surface[1].debris + 57) % DEBRIS as u32,
            17,
            "the next clumps"
        );
        assert!(
            (p.sweep_vel[0] - 1484.6).abs() < 0.1 && p.sweep_vel[1] < 0.0,
            "fast, capped, and up: {:?}",
            p.sweep_vel
        );
        assert_eq!(
            at(&mut snow, 400.2, 70.0, &still).sweep_mask,
            0,
            "barely moved"
        );
        t.set(t.get() + 1.0);
        assert_eq!(
            at(&mut snow, 300.0, 96.0, &still).sweep_mask,
            0,
            "after a pause"
        );
        assert_eq!(at(&mut snow, 300.3, 96.0, &still).sweep_mask, 0);
        let p = at(&mut snow, 300.6, 96.0, &still);
        assert_eq!(
            (p.sweep_mask, p.sweep[0]),
            (0b10, 300.0),
            "a slow pointer sweeps once it has moved far enough"
        );
        // Inside the window, its pile is out of reach; far above it, too.
        at(&mut snow, 300.0, 110.0, &still);
        assert_eq!(at(&mut snow, 340.0, 110.0, &still).sweep_mask, 0);
        at(&mut snow, 300.0, 60.0, &still);
        assert_eq!(at(&mut snow, 340.0, 60.0, &still).sweep_mask, 0);
        // The screen bottom.
        at(&mut snow, 300.0, 980.0, &still);
        assert_eq!(at(&mut snow, 340.0, 980.0, &still).sweep_mask, 1);
        // On the display below, and on one to the right.
        at(&mut snow, 300.0, 982.0, &still);
        assert_eq!(at(&mut snow, 340.0, 982.0, &still).sweep_mask, 0);
        at(&mut snow, 1512.0, 950.0, &still);
        assert_eq!(at(&mut snow, 1512.0, 980.0, &still).sweep_mask, 0);
        // A window dragged along with the pointer keeps its pile.
        at(&mut snow, 300.0, 96.0, &still);
        assert_eq!(
            at(&mut snow, 340.0, 96.0, &[window(7, 140.0)]).sweep_mask,
            0
        );
        // The Dock, once it has stood a frame.
        snow.set_dock(Some(Rect::new(374.0, 896.0, 764.0, 86.0)));
        at(&mut snow, 500.0, 894.0, &still);
        assert_eq!(at(&mut snow, 540.0, 894.0, &still).sweep_mask, 1 << DOCK);
        snow.set_reduce_motion(true);
        at(&mut snow, 300.0, 96.0, &still);
        let p = at(&mut snow, 320.0, 96.0, &still);
        assert!((p.sweep_vel[0] - 600.0 * REDUCED_TEAR).abs() < 1e-3);
    }

    #[test]
    fn a_seam_belongs_only_to_the_two_joined_balls_even_after_a_split() {
        use effects_core::objects::{Desk, Saved};
        let mut snow = snow();
        for radii in [[8., 8., 8.], [53., 39., 26.], [60., 8., 8.]] {
            let [x, y] = [213.25, 472.75];
            let mut desk = Desk::new(
                640.,
                y,
                &[Saved {
                    x,
                    radii: radii.to_vec(),
                }],
            );
            snow.set_objects(desk.balls(), None);
            let p = snow.step(&[], &[]);
            let before = p.ball_seams;
            assert_eq!(&before[0][2..], &[0., 0.]);
            assert_eq!(&before[2][..2], &[0., 0.]);
            for i in 0..2 {
                let [up, width, _, _] = before[i];
                let [_, _, down, other] = before[i + 1];
                assert!(width > 0. && width == other);
                assert!(((p.balls[i][1] - up) - (p.balls[i + 1][1] + down)).abs() < 0.0001);
                for (ball, distance) in [(i, up), (i + 1, down)] {
                    let [rx, ry, ..] = p.ball_shape[ball];
                    assert!(distance > 0. && distance < ry);
                    assert!(((width / rx).powi(2) + (distance / ry).powi(2) - 1.).abs() < 1e-5);
                }
            }
            let head = desk.balls().last().unwrap();
            assert!(desk.grab([x, head.center_y()], 0.));
            snow.set_objects(desk.balls(), None);
            let p = snow.step(&[], &[]);
            assert_eq!(&p.ball_seams[0], &before[0]);
            assert_eq!(&p.ball_seams[1][2..], &before[1][2..]);
            assert_eq!(&p.ball_seams[1][..2], &[0., 0.]);
            assert_eq!(p.ball_seams[2], [0.; 4]);
            desk.release(0.25);
            assert!(desk.step(1. / 60.));
            snow.set_objects(desk.balls(), None);
            assert_eq!(&snow.step(&[], &[]).ball_seams[..3], &before[..3]);
        }
    }

    #[test]
    fn ball_runs_cover_the_mask_once_and_stay_inside_the_list() {
        let runs =
            |count, mask| -> Vec<_> { ball_runs(count, mask).map(|r| [r.start, r.end]).collect() };
        assert!(runs(0, !0).is_empty() && runs(4, 0).is_empty());
        assert_eq!(runs(4, !0), [[0, 4]]);
        assert_eq!(runs(4, !1), [[1, 4]]);
        assert_eq!(runs(4, !2), [[0, 1], [2, 4]]);
        assert_eq!(runs(4, !8), [[0, 3]]);
        assert_eq!(runs(6, 0b101101), [[0, 1], [2, 4], [5, 6]]);
        assert_eq!(runs(99, !0), [[0, BALLS]]);
    }

    #[test]
    fn set_objects_starts_a_new_frame_of_floor_and_dock_paths() {
        let mut snow = snow();
        snow.set_objects(std::iter::empty(), Some([20.0, 90.0]));
        snow.set_dock_scoop(Some([180.5, 240.0]));
        snow.set_foreground(5, true);
        snow.set_scoop_radii([10., 12.]);
        let p = snow.step(&[], &[]);
        assert_eq!(p.scoop, [20.0, 90.0]);
        assert_eq!(p.dock_scoop, [180.5, 240.0]);
        assert_eq!((p.foreground_balls, p.stand_flags), (5, 1));
        assert_eq!(p.scoop_radii, [10., 12.]);

        snow.set_objects(std::iter::empty(), None);
        let p = snow.step(&[], &[]);
        assert_eq!(p.scoop, [0.0; 2]);
        assert_eq!(p.dock_scoop, [0.0; 2]);
        assert_eq!((p.foreground_balls, p.stand_flags), (0, 0));
        assert_eq!(p.scoop_radii, [0.; 2]);
    }

    #[test]
    fn a_landing_loads_the_bed_once_even_when_frame_rate_changes() {
        let mut visit = effects_core::visit::Visit::default();
        let size = [384., 216.];
        visit.start(size, None, &[]);
        let landing = loop {
            let frame = visit.step(1. / 60., size, None, false).unwrap();
            if frame.footprint.is_some() {
                break frame;
            }
        };
        for rates in [[15., 15.], [30., 30.], [60., 60.], [60., 15.], [20., 60.]] {
            let mut snow = snow();
            snow.set_visit(Some(&landing));
            let mut standing = landing;
            standing.footprint = None;
            let mut impulse = 0.;
            for i in 0..12 {
                snow.set_fps(rates[i % 2]);
                let load = snow.step(&[], &[]).foot_load;
                assert!((0.0..=1.0).contains(&load));
                if i >= 6 {
                    assert_eq!(load, 0.);
                }
                impulse += load;
                snow.set_visit(Some(&standing));
            }
            assert!((impulse - 1.).abs() < 1e-6);
            snow.set_visit(Some(&landing));
            assert!(snow.step(&[], &[]).foot_load > 0.);
            snow.set_visit(None);
            assert_eq!(snow.step(&[], &[]).foot_load, 0.);
        }
    }

    #[test]
    fn plow_flags_follow_entry_through_fir_closure() {
        let mut snow = snow();
        let mut plow = effects_core::plow::Plow::default();
        let size = [1512., 982.];
        let dock = Some(Rect::new(126., 897., 1260., 85.));
        snow.set_dock(dock);
        plow.start(size, dock);
        let (mut entry, mut cutting, mut lifted, mut closing) = (false, false, false, false);
        while let Some(frame) = plow.step(0.05, size, dock, true, false) {
            snow.set_plow_frame(Some(&frame));
            let p = snow.step(&[], &[]);
            assert_eq!(p.plow_flags & 8 != 0, frame.stage.is_some());
            assert_eq!(p.plow_slot == DOCK as u32, frame.sweep.is_some());
            entry |= frame.stage.is_some() && !cutting && frame.sweep.is_none();
            cutting |= frame.sweep.is_some();
            lifted |= frame.sweep.is_none() && frame.tire.is_some() && frame.pose.lift > 0.;
            closing |= lifted && frame.stage.is_some() && frame.pose.opacity == 0.;
        }
        assert!(entry && cutting && lifted && closing);
        snow.set_plow_frame(None);
        assert_eq!(snow.step(&[], &[]).plow_flags, 0);
    }

    #[test]
    fn plow_visual_flags_follow_the_current_frame_even_when_the_cut_is_rejected() {
        let mut snow = snow();
        let mut plow = effects_core::plow::Plow::default();
        let size = [1512., 982.];
        let dock = Some(Rect::new(126., 897., 1260., 85.));
        snow.set_dock(dock);
        plow.start(size, dock);
        let mut frame = plow.step(0.9, size, dock, false, false).unwrap();
        for (sweep, slot, reset) in [(frame.sweep, DOCK, 1), (Some([120., 125.]), SLOTS, 0)] {
            frame.sweep = sweep;
            snow.set_plow_frame(Some(&frame));
            let p = snow.step(&[], &[]);
            assert_eq!(p.plow_slot, slot as u32);
            assert_eq!(p.plow_flags, 8 | 4 | reset);
        }
        frame.stage = None;
        frame.sweep = None;
        snow.set_reduce_motion(true);
        snow.set_plow_frame(Some(&frame));
        assert_eq!(snow.step(&[], &[]).plow_flags, 4 | 2);
        snow.set_plow_frame(None);
        assert_eq!(snow.step(&[], &[]).plow_flags, 2);
    }

    #[test]
    fn the_blade_only_pushes_right_on_its_own_surface() {
        let mut snow = snow();
        let idle = SLOTS as u32;
        let path = [500.0, 508.0];
        for motion in [None, Some([20.0, 20.0]), Some([32.0, 28.0])] {
            snow.set_plow(motion, false);
            assert_eq!(snow.step(&[], &[]).plow_slot, idle);
        }
        snow.set_plow(Some(path), true);
        assert_eq!(snow.step(&[], &[]).plow_slot, idle, "no Dock");
        snow.set_dock(Some(Rect::new(374.0, 896.0, 764.0, 86.0)));
        snow.set_plow(Some([120.0, 125.0]), true);
        assert_eq!(snow.step(&[], &[]).plow_slot, idle, "outside the Dock");
        assert_eq!(snow.params().plow_flags, 0);
        for (dock, slot) in [(true, DOCK), (false, 0)] {
            snow.set_plow(Some(path), dock);
            snow.set_objects(std::iter::empty(), None);
            let p = snow.step(&[], &[]);
            assert_eq!(p.plow_slot, slot as u32);
            assert_eq!(p.plow, path);
            assert_eq!(p.debris, 0);
            assert_eq!(p.plow_flags & 1, 1);
            snow.set_plow(Some([508., 514.]), dock);
            assert_eq!(snow.step(&[], &[]).plow_flags & 1, 0);
            snow.set_plow(Some(path), dock);
            assert_eq!(snow.step(&[], &[]).plow_flags & 1, 1);
            snow.set_plow(None, dock);
            let p = snow.step(&[], &[]);
            assert_eq!(p.plow_slot, idle);
            assert_eq!(p.plow_flags & 1, 0);
        }
    }

    #[test]
    fn the_dock_stands_in_front_of_every_window() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        snow.set_dock(Some(Rect::new(374.0, 896.0, 764.0, 86.0)));
        let p = *snow.step(&[window(7, 0.0), window(9, 500.0)], &[]);
        assert_eq!(
            p.surface[DOCK],
            Surface {
                x0: 374.0,
                y: 896.0,
                width: 764.0,
                ..Surface::default()
            }
        );
        assert_eq!(p.rect[0], [374.0, 896.0, 764.0, 86.0]);
        let orders = (p.surface[1].order, p.surface[2].order, p.surface[0].order);
        assert_eq!((p.rects, orders), (3, (1, 2, 3)));
        assert_eq!(p.clear_mask, 0b110 | 1 << DOCK);

        snow.set_dock(None);
        let p = *snow.step(&[window(7, 0.0), window(9, 500.0)], &[]);
        assert_eq!(
            (p.rects, p.surface[DOCK], p.surface[1].order),
            (2, Surface::default(), 0)
        );
    }

    #[test]
    fn a_wide_window_resizing_from_the_left_keeps_the_right_edge_anchored() {
        let mut snow = snow();
        let mut resize = |width| {
            let s = snow
                .step(&[sized_window(1400.0 - width, width)], &[])
                .surface[1];
            (s.col_w, s.had, s.shift, snow.ring.next)
        };
        assert_eq!(resize(2046.0), (2.0, 0, 0, 0));
        assert_eq!(resize(4096.0), (4.0, 1023, -1, 0));
        assert_eq!(resize(2560.0), (2.5, 1024, 0, 0));
        assert_eq!(resize(2048.0), (2.0, 1024, 0, 0));
        assert_eq!(resize(2044.0), (2.0, 1024, 2, 2));
        assert_eq!(resize(2049.0), (2049.0 / 1024.0, 1022, -2, 2));
        assert_eq!(resize(2046.0), (2.0, 1024, 1, 3));
    }

    #[test]
    fn a_resized_window_keeps_its_pile_in_place_and_drops_the_rest() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        let at = |id, x, width| Window {
            id,
            frame: Rect::new(x, 100.0, width, 300.0),
            seen: 0.0,
        };
        // The pile's shift, the clumps taken for what falls, and whether clumps run.
        let step = |snow: &mut Snow, windows: &[Window], held: &[u32]| {
            let before = snow.ring.next;
            let p = *snow.step(windows, held);
            let taken = (snow.ring.next + DEBRIS as u32 - before) % DEBRIS as u32;
            (p.surface[1].shift, taken, p.debris > 0)
        };
        assert_eq!(step(&mut snow, &[at(7, 300.0, 400.0)], &[]), (0, 0, false));
        assert_eq!(step(&mut snow, &[at(7, 300.0, 400.0)], &[]), (0, 0, false));
        assert_eq!(
            step(&mut snow, &[at(7, 300.0, 360.0)], &[]),
            (0, 20, true),
            "the right end falls"
        );
        assert_eq!(snow.params().surface[1].debris, 0);
        assert_eq!(
            step(&mut snow, &[at(7, 341.0, 319.0)], &[]),
            (21, 21, true),
            "the pile stays put and the left end falls"
        );
        assert_eq!(snow.params().surface[1].debris, 20);
        assert_eq!(
            step(&mut snow, &[at(7, 342.0, 318.0)], &[]),
            (0, 1, true),
            "half columns add up"
        );
        assert_eq!(
            step(&mut snow, &[at(7, 200.0, 300.0)], &[]),
            (0, 9, true),
            "moved as it resized, both edges the same way: the pile goes along"
        );
        assert_eq!(
            step(&mut snow, &[at(7, 100.0, 400.0)], &[]),
            (-50, 0, true),
            "grown to the left: the new part starts empty"
        );
        step(&mut snow, &[], &[7]);
        assert_eq!(snow.params().hold_mask, 0b10);
        assert_eq!(
            step(&mut snow, &[at(7, 100.0, 300.0)], &[]),
            (0, 50, true),
            "back from elsewhere, narrower than when it left"
        );
        assert_eq!(step(&mut snow, &[at(7, 120.0, 280.0)], &[]), (10, 10, true));
        let p = *snow.step(&[], &[]);
        assert_eq!(
            (p.surface[1].shed, p.surface[1].shift),
            (SPILL, 0),
            "closed right after a resize, the pile drops from where it is"
        );
        let p = *snow.step(&[at(9, 120.0, 200.0)], &[]);
        assert_eq!(
            (p.clear_mask, p.surface[1].shift, p.surface[1].debris),
            (0b10, 0, 0),
            "a new window starts afresh"
        );
    }

    #[test]
    fn a_dock_that_changes_width_keeps_its_pile_in_place() {
        let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 30.0);
        let at = |snow: &mut Snow, x: f64, width: f64| {
            snow.set_dock(Some(Rect::new(x, 896.0, width, 86.0)));
            let p = snow.step(&[], &[]);
            (p.surface[DOCK].shift, p.clear_mask)
        };
        assert_eq!(
            at(&mut snow, 400.0, 700.0),
            (0, 1 << DOCK),
            "a new Dock starts empty"
        );
        // Grows by tiles of 61 pt, half on each side: 15.25 columns a tile.
        let mut moved = 0;
        for tile in 1..=8 {
            let grown = 30.5 * f64::from(tile);
            let (shift, clear) = at(&mut snow, 400.0 - grown, 700.0 + 2.0 * grown);
            moved += shift;
            assert_eq!(clear, 0);
            assert!(
                (f64::from(moved) * 2.0 + grown).abs() <= 1.0,
                "{moved} columns"
            );
        }
        assert_eq!(moved, -122);
        assert_eq!(
            at(&mut snow, 300.0, 1188.0).0,
            0,
            "a Dock moved whole takes its pile along"
        );
        assert_eq!(at(&mut snow, 330.5, 1127.0), (15, 0), "one tile fewer");
        snow.set_dock(None);
        let p = *snow.step(&[], &[]);
        assert_eq!(
            (p.surface[DOCK].width, p.hold_mask),
            (0.0, 1 << DOCK),
            "a Dock gone for now"
        );
        assert_eq!(
            at(&mut snow, 330.5, 1127.0),
            (0, 0),
            "comes back to its pile"
        );
        assert_eq!(snow.params().hold_mask, 0);
    }

    /// A small bar across the top edge of `window(_, x)`.
    fn bar(id: u32, x: f64) -> Window {
        Window {
            id,
            frame: Rect::new(x + 100.0, 85.0, 200.0, 30.0),
            seen: 0.0,
        }
    }

    #[test]
    fn small_windows_hide_the_pile_behind_them_and_catch_no_snow() {
        let mut snow = snow();
        let p = *snow.step(&[bar(3, 0.0), window(7, 0.0)], &[]);
        assert_eq!((p.rects, p.catching), (2, 0b10));
        assert_eq!(
            p.rect[..2],
            [[100., 85., 200., 30.], [0., 100., 400., 300.]]
        );
        assert_eq!((p.surface[1].order, p.surface[0].order), (1, 2));
        assert_eq!(p.surface[2], Surface::default());
        assert_eq!(snow.piles().map(|(id, ..)| id).collect::<Vec<_>>(), [7]);
    }

    #[test]
    fn a_panel_hides_the_piles_behind_it_and_has_none() {
        let mut snow = snow();
        snow.set_dock(Some(Rect::new(374.0, 896.0, 764.0, 86.0)));
        snow.set_panels(&[5]);
        // The panel is large enough to catch snow, and lies between two app windows.
        let windows = [window(9, 500.0), window(5, 100.0), window(7, 0.0)];
        let p = *snow.step(&windows, &[]);
        assert_eq!((p.rects, p.catching), (4, 0b1010));
        assert_eq!(p.rect[2], [100., 100., 400., 300.]);
        let orders = [1, 2, 3, 0].map(|s| (p.surface[s].order, p.surface[s].width));
        assert_eq!(orders, [(1, 400.), (3, 400.), (0, 0.), (4, 1512.)]);
        assert_eq!(p.clear_mask, 0b110 | 1 << DOCK);

        // Gone, it has nothing to drop.
        let p = *snow.step(&[windows[0], windows[2]], &[]);
        assert_eq!((p.rects, p.debris), (3, 0));
        assert_eq!((p.surface[2].order, p.surface[3]), (2, Surface::default()));
        assert!(p.surface.iter().all(|s| s.shed == 0.));
    }

    #[test]
    fn a_window_that_starts_to_float_drops_its_pile_once() {
        let mut snow = snow();
        let windows = [window(7, 0.0)];
        snow.step(&windows, &[]);
        snow.set_panels(&[7]);
        let p = *snow.step(&windows, &[]);
        assert_eq!((p.rects, p.surface[1].shed), (1, SPILL));
        assert_eq!(snow.piles().count(), 0);
        assert_eq!(snow.step(&windows, &[]).surface[1], Surface::default());
        // Back among the others, it starts afresh.
        snow.set_panels(&[]);
        assert_eq!(snow.step(&windows, &[]).clear_mask, 0b10);
    }

    #[test]
    fn with_more_windows_than_rectangles_the_catching_and_the_front_ones_keep_theirs() {
        let mut snow = snow();
        snow.set_dock(Some(Rect::new(374.0, 896.0, 764.0, 86.0)));
        let bars = |ids: Range<u32>| ids.map(|id| bar(id, f64::from(id)));
        let catching = (1..=20).map(|id| window(id, 0.0));
        let windows: Vec<_> = bars(100..110)
            .chain(catching)
            .chain(bars(200..220))
            .collect();
        let p = *snow.step(&windows, &[]);
        assert_eq!(p.rects as usize, RECTS);
        // The Dock, 10 bars, 14 windows with a pile, 6 without and the first bar behind them.
        assert_eq!(p.catching, 0x3fff << 11);
        let piles: Vec<_> = snow.piles().map(|(id, ..)| id).collect();
        assert_eq!(piles, (1..=14).collect::<Vec<_>>());
        assert_eq!((p.surface[1].order, p.surface[14].order), (11, 24));
        assert_eq!(p.rect[31][0], 300.0);

        // Tiny ones in front leave room for every window with a pile.
        let windows: Vec<_> = bars(100..150)
            .chain((1..=14).map(|id| window(id, 0.0)))
            .collect();
        let p = *snow.step(&windows, &[]);
        assert_eq!((p.rects as usize, p.catching), (RECTS, 0x3fff << 18));
        assert_eq!((p.surface[1].order, p.surface[14].order), (18, 31));
        assert_eq!(p.hold_mask, 0);
    }

    #[test]
    fn far_flakes_fade_around_a_moving_panel() {
        let mut snow = snow();
        snow.set_panels(&[5]);
        snow.step(&[bar(5, 0.0), window(7, 0.0)], &[]);
        let p = *snow.step(&[bar(5, 300.0), window(7, 0.0)], &[]);
        let [x, _, width, _] = p.fade_rect;
        assert!(
            p.fade > 0.0 && x < 100.0 && x + width > 600.0,
            "{x} {width}"
        );
    }

    /// Byte offsets of every member of the WGSL struct `name`, and its size.
    fn wgsl_layout(name: &str) -> (Vec<(String, u32)>, u32) {
        let module = naga::front::wgsl::parse_str(SNOW_WGSL).expect("valid WGSL");
        module
            .types
            .iter()
            .find_map(|(_, ty)| match &ty.inner {
                naga::TypeInner::Struct { members, span } if ty.name.as_deref() == Some(name) => {
                    let offsets = members
                        .iter()
                        .map(|m| (m.name.clone().unwrap_or_default(), m.offset))
                        .collect();
                    Some((offsets, *span))
                }
                _ => None,
            })
            .expect(name)
    }

    /// The value of the WGSL constant `name`.
    fn wgsl_const(name: &str) -> f64 {
        let module = naga::front::wgsl::parse_str(SNOW_WGSL).expect("valid WGSL");
        let (_, c) = module
            .constants
            .iter()
            .find(|(_, c)| c.name.as_deref() == Some(name))
            .expect(name);
        match module.global_expressions[c.init] {
            naga::Expression::Literal(naga::Literal::U32(v)) => v.into(),
            naga::Expression::Literal(naga::Literal::F32(v)) => v.into(),
            ref e => panic!("{name}: {e:?}"),
        }
    }

    #[test]
    fn constants_match_the_shader() {
        for (name, value) in [
            ("SLOTS", SLOTS as f64),
            ("RECTS", RECTS as f64),
            ("DOCK", DOCK as f64),
            ("COLS", COLS as f64),
            ("PEAKS_OFFSET", PEAKS_OFFSET as f64),
            ("BED_SIZE", BED_SIZE as f64),
            ("HEAP_THRESHOLD", HEAP_THRESHOLD.into()),
            ("COL_W", COL_W.into()),
            ("MAX_PARTICLES", MAX_PARTICLES as f64),
            ("DEBRIS", DEBRIS as f64),
            ("DEBRIS_LIFE", DEBRIS_LIFE.into()),
            ("CLOCK_TURNS", CLOCK_TURNS),
            ("SPILL", SPILL.into()),
            ("FIXED", FIXED),
            ("FLOOR_END", dock::FLOOR_END.into()),
            ("BALLS", BALLS as f64),
            ("BLADE_FADE", effects_core::plow::BLADE_FADE),
            (
                "VISITOR_SCALE",
                f64::from(effects_core::visit::SCALE as f32),
            ),
        ] {
            assert_eq!(wgsl_const(name), value, "{name}");
        }
    }

    #[test]
    fn layouts_match_the_shader() {
        let (members, span) = wgsl_layout("Params");
        assert_eq!(span as usize, size_of::<Params>());
        macro_rules! offsets {
            ($ty:ident: $($field:ident),*) => { vec![$((stringify!($field).to_owned(), std::mem::offset_of!($ty, $field) as u32)),*] };
        }
        let rust = offsets!(
            Params: screen,
            time,
            dt,
            count,
            rects,
            seed,
            clear_mask,
            wind,
            deposit,
            front_share,
            front_alpha,
            hold_mask,
            fade,
            debris,
            drift,
            surface,
            rect,
            fade_rect,
            sweep,
            sweep_vel,
            sweep_mask,
            reach,
            clean_mask,
            ball_count,
            scoop,
            dock_scoop,
            plow,
            plow_slot,
            plow_flags,
            tire,
            tire_slot,
            track_mask,
            foot_x,
            foot_load,
            boots,
            window_corner,
            dock_corner,
            dock_glass,
            balls,
            foreground_balls,
            stand_flags,
            scoop_radii,
            ball_shape,
            ball_seams,
            crystal_mode,
            crystal_scale,
            crystal_time,
            crystal_accents,
            gather_slot,
            gather_limit,
            return_x,
            return_units,
            gather_columns,
            scoop_limit,
            return_radius,
            clump,
            grooves,
            cat_contact,
            paw_prints,
            heap,
            supply,
            veil,
            held_balls,
            catching,
            floor_round,
            cat_size,
            forget_prints
        );
        assert_eq!(members, rust);
        assert!(span <= 4096, "exceeds Metal setBytes limit: {span}");
        let (members, span) = wgsl_layout("Surface");
        assert_eq!(span as usize, size_of::<Surface>());
        let rust =
            offsets!(Surface: x0, y, width, order, vel, shed, debris, shift, had, col_w, inv_col_w);
        assert_eq!(members, rust);
        assert_eq!(wgsl_layout("Particle").1 as usize, PARTICLE_BYTES);

        let full = format!(
            "{SNOW_WGSL}\n{}\n{SHATTER_WGSL}",
            include_str!("../../../shaders/tree.wgsl")
        );
        let module = naga::front::wgsl::parse_str(&full)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&full)));
        let span = |name: &str| {
            module
                .types
                .iter()
                .find_map(|(_, ty)| match &ty.inner {
                    naga::TypeInner::Struct { span, .. } if ty.name.as_deref() == Some(name) => {
                        Some(*span as usize)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing WGSL struct {name}"))
        };
        assert_eq!(
            span("ShatterDeposits"),
            size_of::<shatter::ShatterDeposits>()
        );
        assert_eq!(span("ShatterClumps"), size_of::<shatter::ShatterClumps>());
        assert_eq!(span("ShatterPowders"), size_of::<shatter::ShatterPowders>());
        assert_eq!(
            span("ShatterAccessories"),
            size_of::<shatter::ShatterAccessories>()
        );
        for bytes in [
            size_of::<shatter::ShatterDeposits>(),
            size_of::<shatter::ShatterClumps>(),
            size_of::<shatter::ShatterPowders>(),
            size_of::<shatter::ShatterAccessories>(),
        ] {
            assert_eq!(bytes % 16, 0);
            assert!(bytes <= 4096, "exceeds Metal setBytes limit: {bytes}");
        }
    }

    #[test]
    fn premultiplied_check_counts_translucent_and_over_alpha_pixels() {
        let pixels = [
            0, 0, 0, 0, // transparent
            10, 0, 0, 0, // transparent with colour, not translucent
            255, 255, 255, 255, // opaque
            100, 128, 50, 128, // translucent, valid
            129, 0, 0, 128, // channel 0 over alpha
            0, 200, 0, 128, // channel 1 over alpha
            0, 0, 254, 253, // channel 2 over alpha
            1, 1, 1, 1, // boundary alpha 1, valid
            254, 254, 254, 254, // boundary alpha 254, valid
        ];
        assert_eq!(premultiplied_check(&pixels), (6, 3));
        assert_eq!(premultiplied_check(&[]), (0, 0));
    }

    #[test]
    fn shader_smoothstep_edges_are_ordered() {
        let wgsl = [
            SNOW_WGSL,
            include_str!("../../../shaders/tree.wgsl"),
            include_str!("../../../shaders/snowman.wgsl"),
            SHATTER_WGSL,
            include_str!("../../../shaders/star-gate.wgsl"),
            include_str!("../../../shaders/star-path.wgsl"),
            include_str!("../../../shaders/plow.wgsl"),
            &character::shader(),
            include_str!("../../../shaders/granular.wgsl"),
            include_str!("../../../shaders/plow-snow.wgsl"),
            include_str!("../../../shaders/aurora.wgsl"),
            include_str!("../../../shaders/cozy.wgsl"),
            include_str!("../../../shaders/water-details.wgsl"),
            include_str!("../../../shaders/snow-details.wgsl"),
            include_str!("../../../shaders/air.wgsl"),
            include_str!("../../../shaders/skein.wgsl"),
        ]
        .join("\n");
        let module = naga::front::wgsl::parse_str(&wgsl)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&wgsl)));
        let scalar = |exprs: &naga::Arena<naga::Expression>, handle| -> Option<f64> {
            match exprs[handle] {
                naga::Expression::Literal(naga::Literal::F32(v)) => Some(f64::from(v)),
                naga::Expression::Constant(c) => {
                    match module.global_expressions[module.constants[c].init] {
                        naga::Expression::Literal(naga::Literal::F32(v)) => Some(f64::from(v)),
                        _ => None,
                    }
                }
                naga::Expression::Unary {
                    op: naga::UnaryOperator::Negate,
                    expr,
                } => match exprs[expr] {
                    naga::Expression::Literal(naga::Literal::F32(v)) => Some(-f64::from(v)),
                    naga::Expression::Constant(c) => {
                        match module.global_expressions[module.constants[c].init] {
                            naga::Expression::Literal(naga::Literal::F32(v)) => Some(-f64::from(v)),
                            _ => None,
                        }
                    }
                    _ => None,
                },
                _ => None,
            }
        };
        let mut checked = 0usize;
        let mut check_fn = |name: &str, f: &naga::Function| {
            for (_, expr) in f.expressions.iter() {
                if let naga::Expression::Math {
                    fun: naga::MathFunction::SmoothStep,
                    arg,
                    arg1: Some(arg1),
                    ..
                } = *expr
                {
                    checked += 1;
                    if let (Some(lo), Some(hi)) =
                        (scalar(&f.expressions, arg), scalar(&f.expressions, arg1))
                    {
                        assert!(lo < hi, "{name}: smoothstep({lo}, {hi}, ..)");
                    }
                }
            }
        };
        for (_, f) in module.functions.iter() {
            check_fn(f.name.as_deref().unwrap_or("<fn>"), f);
        }
        for ep in &module.entry_points {
            check_fn(&ep.name, &ep.function);
        }
        assert!(
            checked > 80,
            "expected all shader smoothsteps, saw {checked}"
        );
    }

    #[test]
    fn wrapped_clocks_keep_precision_clumps_and_fade_across_the_wrap_and_after_30_days() {
        let run = |start: f64| {
            let mut snow = Snow::new(1512.0, 982.0, DENSITIES[1].1, 60.0);
            snow.set_clock_for_test(start);
            snow.step(&[window(7, 100.0)], &[]);
            // Move window 7 so fade holds across the wrap, then close it so debris lives across.
            let moved = *snow.step(&[window(7, 140.0)], &[]);
            assert!(moved.fade > 0.0);
            let spilled = *snow.step(&[], &[]);
            assert_eq!(spilled.debris, 200);
            let mut prev_bits = spilled.time.to_bits();
            let mut wrapped = false;
            let mut fade_end = None;
            let mut debris_end = None;
            for frame in 1..=300 {
                let p = *snow.step(&[], &[]);
                assert!(p.time.is_finite() && p.crystal_time.is_finite());
                assert!(p.time >= 0.0 && f64::from(p.time) <= CLOCK_PERIOD);
                assert!(p.crystal_time >= 0.0 && f64::from(p.crystal_time) <= CLOCK_PERIOD);
                assert_ne!(
                    p.time.to_bits(),
                    prev_bits,
                    "stuck clock seed at frame {frame} from {start}"
                );
                if p.time < f32::from_bits(prev_bits) {
                    wrapped = true;
                }
                prev_bits = p.time.to_bits();
                if fade_end.is_none() && p.fade == 0.0 {
                    fade_end = Some(frame);
                }
                if debris_end.is_none() && p.debris == 0 {
                    debris_end = Some(frame);
                }
            }
            (wrapped, fade_end, debris_end)
        };
        let (fresh_wrap, fresh_fade, fresh_debris) = run(0.0);
        assert!(!fresh_wrap);
        assert!(fresh_fade.is_some() && fresh_debris.is_some());

        // Start 0.1 s before the wrap so both fade hold (0.25 s) and debris (4 s) cross it.
        let (did_wrap, wrap_fade, wrap_debris) = run(CLOCK_PERIOD - 0.1);
        assert!(did_wrap, "clock should wrap during the run");
        assert_eq!(wrap_fade, fresh_fade);
        assert_eq!(wrap_debris, fresh_debris);

        // Start after 30 days of uptime.
        let (_, late_fade, late_debris) = run(30.0 * 86_400.0);
        assert_eq!(late_fade, fresh_fade);
        assert_eq!(late_debris, fresh_debris);

        // Even at 120 Hz after 30 days, adjacent frames have distinct f32 times.
        let mut fast = Snow::new(1512.0, 982.0, DENSITIES[1].1, 120.0);
        fast.set_clock_for_test(30.0 * 86_400.0 + CLOCK_PERIOD - 0.05);
        let mut prev = fast.step(&[], &[]).time.to_bits();
        for _ in 0..20 {
            let next = fast.step(&[], &[]).time.to_bits();
            assert_ne!(next, prev);
            prev = next;
        }
    }

    #[test]
    fn wide_dock_stretches_columns_and_gathers_past_2048_points() {
        let mut snow = Snow::new(2560.0, 900.0, DENSITIES[1].1, 30.0);
        // Up to 2048 pt, the Dock stays on standard 2 pt columns.
        snow.set_dock(Some(Rect::new(0.0, 840.0, 2048.0, 60.0)));
        let normal = snow.step(&[], &[]).surface[DOCK];
        assert_eq!(
            (normal.width, normal.col_w, normal.inv_col_w),
            (2048.0, 2.0, 0.5)
        );

        // Wider than 2048 pt, the Dock stretches columns like the floor and windows.
        snow.set_dock(Some(Rect::new(0.0, 840.0, 2560.0, 60.0)));
        let wide = snow.step(&[], &[]).surface[DOCK];
        assert_eq!((wide.width, wide.col_w, wide.inv_col_w), (2560.0, 2.5, 0.4));

        // Sweeping past 2048 pt gathers a snowball on the Dock instead of rejecting it as unstable.
        let mut desk = effects_core::objects::Desk::new(2560.0, 900.0, &[]);
        snow.set_pointer(0.0, [2150.0, 838.0]);
        snow.step_objects(
            &mut desk,
            effects_core::ObjectLayer::Behind,
            &[],
            0.0,
            Some(0),
        );
        snow.step(&[], &[]);
        let mut formed = false;
        let mut scooped = Some(0);
        for i in 1..=15 {
            let t = f64::from(i) / 30.0;
            let x = 2150.0 + f64::from(i) * 14.0;
            snow.set_pointer(t, [x, 838.0]);
            snow.step_objects(
                &mut desk,
                effects_core::ObjectLayer::Behind,
                &[],
                t,
                scooped,
            );
            let p = *snow.step(&[], &[]);
            if desk.count() > 0 {
                formed = true;
                break;
            }
            assert_eq!(p.gather_slot, DOCK as u32, "step {i}");
            scooped = Some(1 + p.gather_limit);
        }
        assert!(
            formed,
            "should gather a snowball past 2048 pt on a wide Dock"
        );
    }
}
