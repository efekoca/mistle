//! A resident advances only on the selected screen's snow frames.
#[cfg(test)]
use crate::COL_W;
use crate::{COLS, DOCK, SLOTS, Snow};
use bytemuck::{Pod, Zeroable};
use effects_core::{
    CatCoat, Rect,
    cat::{
        CatSchedule, CatTiming, Event, Facing, Frame, IdleSample, Input, REACH, Stage, State,
        Surface, purr::Sample,
    },
    objects::{play::View, shelf, support_moved},
    plow::Plow,
    visit::{CatPlace, Host, Visit},
};

mod assets;
pub use assets::{Captures, Load, Loader, captures_dir};
mod attention;
mod bed;
mod carry;
mod dusting;
mod frames;
pub mod model;
mod nest;
mod perch;
mod refuge;
mod rest;
mod world;
pub use frames::{Bytes, FrameSet};
mod play;
pub(crate) use bed::Bed;
pub use bed::BedFrame;
pub use play::Play;
use world::{Size, World};
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

/// Caches the local hour on the render thread so advancing frames avoid per-frame clock queries.
#[derive(Default)]
pub struct HourCache {
    hour: u8,
    due: Option<f64>,
}

impl HourCache {
    pub const fn new() -> Self {
        Self {
            hour: 12,
            due: None,
        }
    }

    pub fn hour(&mut self, now: f64, read: impl FnOnce() -> u8) -> u8 {
        if self.due.is_none_or(|due| now >= due) {
            self.hour = read() % 24;
            self.due = Some(now + 60.);
        }
        self.hour
    }
}

/// A display that may host the resident.
#[derive(Clone, Copy, Debug)]
pub struct Display {
    pub floor: f64,
    pub dock: Option<Rect>,
    pub enabled: bool,
}

/// The primary display is first. Once chosen, the resident stays on its display
/// while that display remains connected and enabled; a pause freezes it there.
pub fn display(current: Option<usize>, displays: impl Iterator<Item = Display>) -> Option<usize> {
    let mut primary = None;
    let mut docked = None;
    for (i, d) in displays.enumerate() {
        if !d.enabled {
            continue;
        }
        if current == Some(i) {
            return Some(i);
        }
        primary.get_or_insert(i);
        if docked.is_none() && shelf(d.dock, d.floor).is_some() {
            docked = Some(i);
        }
    }
    docked.or(primary)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Remove,
    Freeze,
    Advance,
}

pub fn action(selected: bool, pausing: bool) -> Action {
    if !selected {
        Action::Remove
    } else if pausing {
        Action::Freeze
    } else {
        Action::Advance
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Uniforms {
    pub anchor: [f32; 2],
    slot: u32,
    from_slot: u32,
    land_t: f32,
    from_dock_x0: f32,
    from_dock_width: f32,
    dusting: f32,
    pub paws: [f32; 4],
    pub weights: [f32; 4],
}

impl Default for Uniforms {
    fn default() -> Self {
        Self {
            anchor: [0.; 2],
            slot: 0,
            from_slot: 0,
            land_t: 1.,
            from_dock_x0: 0.,
            from_dock_width: 0.,
            dusting: 0.,
            paws: [0.; 4],
            weights: [0.; 4],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PawSlot {
    Floor,
    Dock,
    Window(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PawPrint {
    pub x: f32,
    pub slot: PawSlot,
    pub shape: Impression,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Impression {
    Paw { near: bool },
    Rest { radius: f32, depth: f32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PawPrints {
    pub(super) contact: [[f32; 4]; 4],
    items: [Option<PawPrint>; 4],
    len: usize,
}

impl PawPrints {
    pub fn push(&mut self, print: PawPrint) {
        if self.len < self.items.len() {
            self.items[self.len] = Some(print);
            self.len += 1;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn take(&mut self) -> Self {
        std::mem::take(self)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl IntoIterator for PawPrints {
    type Item = PawPrint;
    type IntoIter = std::iter::Flatten<std::array::IntoIter<Option<PawPrint>, 4>>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter().flatten()
    }
}

#[derive(Default)]
enum Paw {
    #[default]
    Rest,
    Swing,
    Planted(f32),
}

#[derive(Default)]
struct Footfalls {
    facing: Option<Facing>,
    paws: [Paw; 4],
    last_fore: [Option<f32>; 2],
    released: [Option<(f32, bool)>; 4],
    len: usize,
}

impl Footfalls {
    fn push_release(&mut self, x: f32, near: bool) {
        if self.len < self.released.len() {
            self.released[self.len] = Some((x, near));
            self.len += 1;
        }
    }

    fn sample(&mut self, facing: Facing, anchor: f32, paws: [[f32; 2]; 4], weights: [f32; 4]) {
        if self.facing != Some(facing) {
            *self = Self {
                facing: Some(facing),
                ..Self::default()
            };
        }
        let sign = facing.sign() as f32;
        // Emit a print as soon as the paw lifts off. A hind paw steps into
        // its forepaw's track, so skip emitting a duplicate when the forepaw
        // already stamped that spot on the same side.
        for foot in 0..4 {
            let side = foot / 2;
            let fore = foot % 2 == 0;
            let load = weights[foot];
            if load <= 0.05 {
                if let Paw::Planted(x) = self.paws[foot] {
                    if fore {
                        self.last_fore[side] = Some(x);
                        self.push_release(x, side == 0);
                    } else if self.last_fore[side].is_some_and(|fx| (fx - x).abs() <= 3.0) {
                        self.last_fore[side] = None;
                    } else {
                        self.push_release(x, side == 0);
                    }
                }
                self.paws[foot] = Paw::Swing;
            } else if load >= 0.30 && !matches!(self.paws[foot], Paw::Rest) {
                // Undo the 63° camera's lateral projection (0.329 × 18 pt × cos 63°)
                // and centre each fore/hind pair on their shared direct-register spot.
                let lateral = if side == 0 { 2.69 } else { -2.69 };
                let register = if fore { -1.35 } else { 1.35 };
                self.paws[foot] =
                    Paw::Planted(anchor + paws[foot][0] + (lateral + register) * sign);
            }
        }
    }

    fn drain(&mut self, slot: PawSlot, out: &mut PawPrints) {
        let len = std::mem::take(&mut self.len);
        for item in &mut self.released[..len] {
            if let Some((x, near)) = item.take() {
                out.push(PawPrint {
                    x,
                    slot,
                    shape: Impression::Paw { near },
                });
            }
        }
    }

    fn translate(&mut self, dx: f32) {
        for paw in &mut self.paws {
            if let Paw::Planted(x) = paw {
                *x += dx;
            }
        }
        for x in self.last_fore.iter_mut().flatten() {
            *x += dx;
        }
        for (x, _) in self.released[..self.len].iter_mut().flatten() {
            *x += dx;
        }
    }
}

pub const CAT_MAX_VERTICES: usize = 12;
pub const CAT_MAX_INDICES: usize = 18;

#[derive(Clone, Copy, Default, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub world: [f32; 2],
    pub atlas: [f32; 2],
    pub opacity: f32,
    pub feather: f32,
}

#[derive(Default)]
pub struct Drawing {
    size: Size,
    uniforms: Uniforms,
    count: usize,
    /// In screen points from the anchor.
    vertices: [Vertex; CAT_MAX_VERTICES],
    frames: Option<FrameSet>,
    carried_paws: [Option<[f32; 2]>; 4],
    footfalls: Footfalls,
    contact: play::Contact,
    snow_bounds: [Rect; 2],
    release: dusting::Release,
    grip: Option<refuge::Grip>,
    /// Off the end of a Dock with this `[x0, width]`.
    dive: Option<(effects_core::cat::Fall, [f32; 2])>,
    parts: [Option<Part>; 3],
}

/// The head, the chest or the hips as drawn, inside the fur.
#[derive(Clone, Copy)]
struct Part {
    center: [f64; 2],
    axes: [f64; 2],
}

impl Drawing {
    pub(super) fn clear_footfalls(&mut self) {
        self.footfalls = Footfalls::default();
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// As the shader wants them, in screen points.
    pub fn uniforms(&self) -> Uniforms {
        let size = self.size.0 as f32;
        let u = self.uniforms;
        Uniforms {
            anchor: u.anchor.map(|v| v * size),
            from_dock_x0: u.from_dock_x0 * size,
            from_dock_width: u.from_dock_width * size,
            paws: u.paws.map(|x| x * size),
            ..u
        }
    }

    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices[..self.count * 4]
    }

    pub fn indices(&self) -> &[u16] {
        const INDICES: [u16; CAT_MAX_INDICES] =
            [0, 1, 2, 2, 1, 3, 4, 5, 6, 6, 5, 7, 8, 9, 10, 10, 9, 11];
        &INDICES[..self.count * 6]
    }

    pub fn update(&mut self, frame: &Frame<'_>, y: f32) {
        // Isolated gallery clips have no resident to collect the incoming coat.
        let clearing = dusting::clearing(frame.state, frame.stage);
        self.update_with(
            frame,
            [frame.x as f32, y],
            None,
            0.,
            if clearing { 1. } else { 0. },
        );
    }

    fn update_with(
        &mut self,
        frame: &Frame<'_>,
        anchor: [f32; 2],
        landing: Option<Landing>,
        swing: f32,
        amount: f32,
    ) {
        let u = &mut self.uniforms;
        u.anchor = anchor;
        u.dusting = amount;
        let lane = if frame.on_dock { DOCK as u32 } else { 0 };
        u.slot = if self.grip.is_some() || matches!(frame.state, State::Carried | State::Dangle) {
            SLOTS as u32
        } else {
            lane
        };
        u.from_slot = landing.map_or(u.slot, |l| l.from_slot);
        u.land_t = landing.map_or(1., |l| l.progress);
        [u.from_dock_x0, u.from_dock_width] = landing.map_or([0.; 2], |l| l.from_dock);
        if self.grip.is_some() {
            // The snow lets go of the paws as the cat flies off and takes them again as it lands.
            u.land_t = refuge::Grip::flown(frame);
            if frame.state == State::Alight {
                u.slot = lane;
            } else {
                u.from_slot = lane;
            }
        }
        if let Some((fall, dock)) = self.dive {
            (u.from_slot, u.slot) = (DOCK as u32, 0);
            u.land_t = fall.down as f32;
            [u.from_dock_x0, u.from_dock_width] = dock;
        }
        if let Some(boxed) = frame.boxed {
            u.boxed(boxed.within, landing.is_some());
        }
        self.sample_frame(frame, swing, landing);
    }
}

#[derive(Default)]
struct Passing {
    visit: bool,
    guest: bool,
    raised: bool,
    plow: bool,
}

/// The cat turns to a guest who is this close, and looks after one until then.
const GUEST: f64 = 340.;
/// Seconds until nothing of a purr comes past a window.
const MUFFLED: f32 = 0.15;
/// From the middle of the cat's head to the top of it, between the ears.
const CROWN: f64 = 8.8;

/// Lead distance in points ahead of the cat at which an approaching snowplow triggers a reaction.
const PLOW_NOTICE_LEAD: f64 = 95.0;
/// Trailing margin in points so a cat dropped right beside a moving plow can still react.
const PLOW_NOTICE_TRAIL: f64 = 40.0;

impl Passing {
    /// How close they are to her counts on the screen: they don't grow along with her.
    fn events(
        &mut self,
        lane: Option<bool>,
        boxed: bool,
        (cat_x, size): (f64, f64),
        visit: &Visit,
        plow: &Plow,
        out: &mut [Event],
    ) -> usize {
        let cat_x = cat_x * size;
        // A visitor leaves the cat in the box alone.
        let visiting = !boxed && lane.is_some_and(|dock| visit.passes(cat_x, dock));
        let raised = visiting && visit.lantern_raised();
        let plowing = lane.is_some() && plow.on_dock() == lane;
        let mut n = 0;
        if visiting != self.visit {
            out[n] = if visiting {
                Event::HesperStart
            } else {
                Event::HesperEnd
            };
            n += 1;
        }
        let guest = visit
            .guest()
            .filter(|x| visiting && (x - cat_x).abs() < GUEST);
        if let Some(x) = guest {
            let strokes = visit.strokes();
            out[n] = Event::HesperNear {
                x: x / size,
                strokes,
            };
            n += 1;
        }
        if raised && !self.raised {
            out[n] = Event::LanternRaised;
            n += 1;
        }
        if plowing != self.plow {
            out[n] = Event::PlowPassing(plowing);
            n += 1;
        }
        if let Some(bounds) = plow.bounds().filter(|_| plowing) {
            let tip = bounds.x + bounds.width - f64::from(effects_core::plow::BLADE_RUNOUT);
            if tip >= cat_x - PLOW_NOTICE_LEAD && bounds.x <= cat_x + PLOW_NOTICE_TRAIL {
                out[n] = Event::PlowNear;
                n += 1;
            }
        }
        self.visit = visiting;
        self.guest = guest.is_some();
        self.raised = raised;
        self.plow = plowing;
        n
    }
}

#[derive(Clone, Copy)]
struct Landing {
    from: [f32; 2],
    from_slot: u32,
    from_dock: [f32; 2],
    progress: f32,
    curve_start: f32,
    local_start: f32,
    fall_ms: f32,
    support_lost: bool,
    /// Off a refuge with a push instead of a drop.
    leaping: bool,
    reduced: bool,
}

impl Landing {
    fn at(&self, target: [f32; 2], screen: [f32; 2]) -> [f32; 2] {
        let across = if self.leaping {
            self.progress.sqrt()
        } else {
            self.progress
        };
        // The last frame may have been on a larger display before a DPI change.
        let [x, y] = [0, 1].map(|i| self.from[i].min(screen[i]));
        [
            x + (target[0] - x) * across,
            y + (target[1] - y) * self.progress,
        ]
    }
}

pub struct Cat {
    schedule: CatSchedule,
    wanted_size: f64,
    elapsed_ms: f64,
    passing: Passing,
    window_perches: Option<perch::Limits>,
    perch: Option<perch::Perch>,
    closed_window: Option<u32>,
    /// The tree's near side, as a way out of the plow's path.
    tree: Option<effects_core::objects::Flank>,
    flight: Option<refuge::Flight>,
    /// How high the Dock under her is, and the highest it has been since it took her.
    dock_y: Option<f64>,
    dock_top: f64,
    /// Last Dock `[x0, width]` while perched on it, so a landing after Dock
    /// disappearance can still blend from the held Dock snow pile.
    dock_span: [f32; 2],
    landing: Option<Landing>,
    state: State,
    stage: Stage,
    dusting: dusting::Dusting,
    /// A window is in front of her.
    covered: bool,
    /// How much of her purr comes past it.
    heard: f32,
    heard_at: u64,
    nest: Option<nest::Nest>,
    over_box: bool,
    /// She has come out of the box and still stands before the balls beside it.
    leaves_box: bool,
    behind_box: bool,
    within_box: f64,
    pub drawing: Drawing,
    bed: Bed,
    needs_bed: bool,
    pendulum: carry::Pendulum,
    // Pointer height before the feet push the visible body off the floor.
    grip_y: f64,
    petting: bool,
    attention: attention::Attention,
    rest: Option<rest::Rest>,
    footfall_support: Option<PawSlot>,
    pending_paws: PawPrints,
    snowing: Option<bool>,
    snowfall_stopped: bool,
}

impl Cat {
    pub fn new(seed: u64, snow: &Snow, timing: CatTiming) -> Self {
        Self::sized(seed, snow, timing, 1.)
    }

    /// She is drawn `size` times as large as in her rig.
    pub fn sized(seed: u64, snow: &Snow, timing: CatTiming, size: f64) -> Self {
        let world = World::new(snow, size);
        let [width, height] = world.screen;
        let d = world.ledge();
        let (left, span) = d.map_or((0., width), |d| (d.x, d.width));
        let x = left + timing.edge_margin + (span - 2. * timing.edge_margin) * 0.25;
        let dusting = dusting::Dusting::new(timing.snow_fill);
        let mut schedule = CatSchedule::new(seed, x * size, timing);
        schedule.resize(size);
        let mut drawing = Drawing {
            size: Size(size),
            ..Drawing::default()
        };
        drawing.uniforms.anchor = [x, d.map_or(height, |d| d.y)].map(|v| v as f32);
        drawing.uniforms.slot = if d.is_some() { DOCK as u32 } else { 0 };
        drawing.uniforms.from_slot = drawing.uniforms.slot;
        Self {
            dusting,
            schedule,
            wanted_size: size,
            elapsed_ms: 0.,
            passing: Passing::default(),
            window_perches: None,
            perch: None,
            closed_window: None,
            tree: None,
            flight: None,
            dock_y: d.map(|d| d.y),
            dock_top: f64::INFINITY,
            dock_span: world.dock_span(),
            landing: None,
            state: State::Sit,
            stage: Stage::Hold,
            covered: false,
            heard: 0.,
            heard_at: 0,
            nest: None,
            over_box: false,
            leaves_box: false,
            behind_box: false,
            within_box: 0.,
            bed: Bed::default(),
            needs_bed: false,
            pendulum: carry::Pendulum::default(),
            grip_y: 0.,
            petting: false,
            attention: attention::Attention::default(),
            rest: None,
            footfall_support: None,
            pending_paws: PawPrints::default(),
            snowing: None,
            snowfall_stopped: false,
            drawing,
        }
    }

    /// Bring the cat in from outside the screen, before the first step: walking along the
    /// floor or, where a Dock leaves no room for that, jumping down onto the Dock.
    pub fn arriving(mut self, snow: &Snow) -> Self {
        let world = World::new(snow, self.drawing.size.0);
        let [width, height] = world.screen;
        let d = world.ledge();
        let surface = Surface {
            floor: [0., width],
            dock: d.map(|d| [d.x, d.x + d.width]),
            turn_margin: REACH,
        };
        let u = &mut self.drawing.uniforms;
        if let Some(x) = self.schedule.arrive(surface) {
            // Only a Dock that reaches the screen edge can be walked onto.
            let d = d.filter(|d| d.x <= 0.);
            u.anchor = [x as f32, d.map_or(height, |d| d.y) as f32];
            u.slot = if d.is_some() { DOCK as u32 } else { 0 };
            self.dock_y = d.map(|d| d.y);
        } else {
            let top = -REACH;
            let fall = [height, d.map_or(height, |d| d.y)].map(|y| (y - top) * world.size);
            self.schedule
                .leave_edge(f64::from(u.anchor[0]), surface, fall);
            u.anchor[1] = top as f32;
            u.slot = SLOTS as u32;
            self.dock_y = None;
        }
        u.from_slot = u.slot;
        self
    }

    pub fn notify_snowfall_stopped(&mut self) {
        self.snowing = Some(false);
        self.snowfall_stopped = true;
        self.schedule.cancel_pending_snow_watch();
    }

    pub fn take_paw_prints(&mut self) -> PawPrints {
        let mut prints = self.pending_paws.take();
        let size = self.drawing.size.0 as f32;
        for print in prints.items.iter_mut().flatten() {
            print.x *= size;
            if let Impression::Rest { radius, .. } = &mut print.shape {
                *radius *= size;
            }
        }
        prints
    }

    pub fn size(&self) -> f64 {
        self.drawing.size.0
    }

    /// How many times as large as in her rig she is to be drawn.
    pub fn set_size(&mut self, size: f64) {
        self.wanted_size = size;
    }

    /// Gives her that size once she is done with what she aims at the world around her. Returns
    /// the one she has.
    fn resize(&mut self) -> f64 {
        let (was, size) = (self.size(), self.wanted_size);
        if size == was || self.visible().is_some() && !self.schedule.resizable(size) {
            return was;
        }
        self.schedule.resize(size);
        self.drawing.size = Size(size);
        let by = was / size;
        let wide = by as f32;
        let u = &mut self.drawing.uniforms;
        u.anchor = u.anchor.map(|v| v * wide);
        self.dock_y = self.dock_y.map(|y| y * by);
        self.dock_top *= by;
        self.dock_span = self.dock_span.map(|v| v * wide);
        self.drawing.clear_footfalls();
        if let Some(rest) = &mut self.rest {
            rest.anchor *= wide;
        }
        if let Some(edge) = &mut self.perch {
            edge.rescale(by);
        }
        self.nest = None;
        self.attention.freeze();
        size
    }

    pub fn set_local_hour(&mut self, hour: u8) {
        self.schedule.set_local_hour(hour);
    }

    pub fn set_purr(&mut self, on: bool) {
        self.schedule.set_purr(on);
    }

    pub fn purr(&self) -> Sample {
        let mut sample = self.schedule.purr();
        sample.gain *= self.visible().map_or(0., |_| self.heard);
        sample
    }

    pub fn visible(&self) -> Option<&Drawing> {
        (self.drawing.count() != 0).then_some(&self.drawing)
    }

    /// Where a visitor finds her.
    pub fn place(&self) -> CatPlace {
        let size = self.size();
        CatPlace {
            size,
            space: self.space().scaled(size),
            seat: self.seat().map(|x| x * size),
        }
    }

    fn seat(&self) -> Option<f64> {
        let there = self.visible().is_some() && self.perch.is_none() && !self.covered;
        self.schedule.seat().filter(|_| there)
    }

    /// What a visitor who has come for the cat sees of it.
    fn host(&self, snow: &Snow, visit: &Visit) -> Option<Host> {
        let size = self.size();
        let seat = self.seat()? * size;
        let lifts = self.bed.visitor_lifts(snow, visit.lantern()? as f32);
        let lifts = lifts.map(|lifts| lifts.map(f64::from));
        let ready = self.schedule.receives();
        let head = self.drawing.head_center(&self.bed, snow).filter(|_| ready);
        Some(Host {
            size,
            seat,
            crown: head.map(|[x, y]| {
                let up = lifts.map_or(0., |[boots, _]| boots);
                [x * size, (y - CROWN) * size + up]
            }),
            ground: lifts.map(|[boots, lantern]| lantern - boots),
        })
    }

    /// Where she is, with room for the steps she is taking.
    fn space(&self) -> Rect {
        let timing = self.schedule.timing();
        let step = match self.state {
            State::Walk => timing.cycle_distance,
            State::Start | State::Stop => timing.ramp_distance,
            _ => 0.,
        };
        let r = self.bounds();
        Rect::new(r.x - step, r.y, r.width + 2. * step, r.height)
    }

    fn bounds(&self) -> Rect {
        let [x, y] = self.drawing.uniforms.anchor.map(f64::from);
        if let (Some(_), Some(body)) = (self.drawing.grip, self.drawing.parts[1]) {
            // Upright on an edge the cat is beside its anchor.
            let [x, y] = [x + body.center[0], y + body.center[1]];
            return Rect::new(x - REACH, y - 60., 2. * REACH, 104.);
        }
        Rect::new(x - REACH, y - 52., 2. * REACH, 52.)
    }

    /// Where she is drawn. The tip of a tail or a paw can reach a little further.
    pub(crate) fn drawn(&self) -> Option<Rect> {
        self.visible().map(|_| self.bounds().scaled(self.size()))
    }

    /// Samples an isolated clip for offscreen fixtures. Live scenes advance through Play.
    pub fn step(
        &mut self,
        snow: &Snow,
        idle: Option<IdleSample>,
        visit: &Visit,
        plow: &Plow,
    ) -> Frame<'_> {
        let now = self.elapsed_ms.round() as u64;
        self.elapsed_ms += f64::from(snow.params().dt) * 1000.;
        let p = snow.params();
        let [x, y, w, h] = p.fade_rect.map(f64::from);
        self.step_at(
            World::new(snow, self.size()),
            idle,
            (visit, plow),
            now,
            &[],
            View {
                windows: &[],
                dock: snow.dock(),
                fade: (p.fade >= 1.).then_some(Rect::new(x, y, w, h)),
            },
        )
    }

    fn head_buried(&self, snow: &Snow, head: [f64; 2]) -> bool {
        let p = snow.params();
        let [x, y] = head.map(|v| v * self.size());
        self.bed.slots().into_iter().any(|slot| {
            p.surface[slot].width > 0.
                && self.bed.fresh(snow, slot)
                && f64::from(self.bed.snow_top(p, slot, x as f32)) <= y
        })
    }

    fn check_attention(
        &mut self,
        now: u64,
        world: World<'_>,
        (visit, plow): (&Visit, &Plow),
        events: &[Event],
        view: View<'_>,
        dock: Option<Rect>,
    ) -> Option<f32> {
        let World { snow, screen, .. } = world;
        let pointer = world
            .pointer()
            .filter(|[x, y]| x.is_finite() && y.is_finite());
        let idle = |waiting_first_frame| attention::Sample {
            now_ms: now,
            screen,
            pointer,
            head: None,
            lift: 0.,
            waiting_first_frame,
            pointer_visible: false,
            eligible: false,
        };
        let blocked_lane = self.passing.visit || self.passing.plow;
        let support_changed = || match (self.dock_y, dock) {
            (Some(prev_y), Some(d)) => (d.y - prev_y).abs() > 0.5,
            (Some(_), None) => true,
            (None, Some(d)) => {
                let x = f64::from(self.drawing.uniforms.anchor[0]);
                (d.x..=d.x + d.width).contains(&x)
            }
            (None, None) => false,
        };
        let interrupted = || {
            events.iter().any(|e| {
                matches!(
                    e,
                    Event::Pressed
                        | Event::Petted
                        | Event::PickedUp
                        | Event::Dropped { .. }
                        | Event::BallNear(_)
                        | Event::BallContact { .. }
                        | Event::Caught(_)
                        | Event::BallGone(_)
                        | Event::HesperStart
                        | Event::LanternRaised
                        | Event::PlowPassing(true)
                        | Event::PlowNear
                        | Event::Flee(_)
                        | Event::SnowAccumulated
                        | Event::SupportLowered
                        | Event::Pause
                )
            })
        };
        if self.drawing.frames.is_none()
            || snow.reduce_motion
            || blocked_lane
            || support_changed()
            || interrupted()
        {
            return self.attention.step(idle(false));
        }
        if self.drawing.preview_frame().is_none() {
            return self.attention.step(idle(true));
        }
        if self.petting
            || self.landing.is_some()
            || !matches!(self.state, State::Sit | State::Loaf)
            || self.stage != Stage::Hold
            || self.schedule.target().is_some()
            || self.schedule.impact().is_some()
        {
            return self.attention.step(idle(false));
        }
        let Some(head) = self.drawing.head_center(&self.bed, snow) else {
            return self.attention.step(idle(false));
        };
        let passed = |at: [f64; 2]| {
            let on_screen = at.map(|v| v * world.size);
            let guests = [visit.bounds(), plow.bounds()];
            guests.iter().flatten().any(|r| r.contains(on_screen))
        };
        let head_clear = !passed(head) && !self.head_buried(snow, head) && view.visible(head);
        let pointer_visible = head_clear
            && pointer.is_some_and(|at| {
                attention::in_target(at, head, screen) && !passed(at) && view.visible(at)
            });
        self.attention.step(attention::Sample {
            now_ms: now,
            screen,
            pointer,
            head: Some(head),
            lift: f64::from(self.drawing.fresh_lift(&self.bed, snow)),
            waiting_first_frame: false,
            pointer_visible,
            eligible: head_clear,
        })
    }

    /// The `view` is in screen points.
    fn step_at(
        &mut self,
        world: World<'_>,
        idle: Option<IdleSample>,
        (visit, plow): (&Visit, &Plow),
        now: u64,
        signals: &[Event],
        view: View<'_>,
    ) -> Frame<'_> {
        let World {
            snow,
            size,
            screen: [width, bottom],
            ..
        } = world;
        let on_screen = view;
        let windows = world.windows(view.windows);
        let mut view = world.view(view, &windows);
        let nest = self.nest(bottom);
        self.schedule
            .set_box(nest.map(|nest| nest.x()), nest.is_some_and(|n| n.rests));
        self.schedule.hold_over_box(self.over_box);
        let boxed = self.schedule.in_box();
        let mut lost = false;
        if let Some(edge) = self.perch
            && !signals.iter().any(|e| matches!(e, Event::Dropped { .. }))
        {
            self.perch = self.follow_window(world, view, edge);
            lost = self.perch.is_none();
        }
        let d = world.ledge().filter(|_| self.perch.is_none());
        let floor = self.perch.map_or(bottom, |edge| edge.y());
        if self.skips_drag_fade() {
            view.fade = None;
        }
        // In front of the windows nothing hides, shelters or muffles her.
        let front = world.in_front();
        let seen = View {
            windows: if front { &[] } else { view.windows },
            fade: view.fade.filter(|_| !front),
            ..view
        };
        let surface = Surface {
            floor: self.perch.map_or([0., width], |edge| edge.span),
            dock: d.map(|d| [d.x, d.x + d.width]),
            turn_margin: REACH,
        };
        let input = Input {
            surface,
            idle,
            reduced: snow.reduce_motion,
        };
        let mut events = [Event::HesperEnd; 16];
        let cat_x = f64::from(self.drawing.uniforms.anchor[0]);
        let lane = self.perch.is_none().then_some(self.dock_y.is_some());
        self.schedule.set_on_lane(lane.is_some());
        let mut n = self
            .passing
            .events(lane, boxed, (cat_x, size), visit, plow, &mut events);
        if self.passing.visit {
            let before = if front { &[] } else { on_screen.windows };
            visit.welcome(self.host(snow, visit), before, on_screen.dock);
        }
        let now_snowing = snow.falling() > 0;
        let was_snowing = self.snowing.replace(now_snowing);
        let stopped = std::mem::take(&mut self.snowfall_stopped);
        if was_snowing == Some(false) && now_snowing {
            events[n] = Event::SnowfallStarted;
            n += 1;
        } else if (was_snowing == Some(true) || stopped) && !now_snowing {
            events[n] = Event::SnowfallStopped;
            n += 1;
        }
        let lowered = self.dock_y.is_some()
            && d.is_some_and(|d| d.y > self.dock_top && support_moved(true, d.y - self.dock_top));
        if lowered {
            events[n] = Event::SupportLowered;
            n += 1;
        }
        if let Some(event) = self.collect_snow(now, snow, seen) {
            events[n] = event;
            n += 1;
        }
        events[n..n + signals.len()].copy_from_slice(signals);
        n += signals.len();
        let margin = self.schedule.timing().edge_margin;
        let lane_at = |x: f64| {
            let (span, dock) = surface.span(x, margin);
            refuge::Lane {
                span,
                y: d.filter(|_| dock).map_or(floor, |d| d.y),
                round: if dock {
                    f64::from(snow.params().dock_glass[3]) / size
                } else {
                    0.
                },
                dock,
                plowed: plow.on_dock() == Some(dock),
                roof: refuge::ROOF / size,
            }
        };
        let held = signals
            .iter()
            .any(|e| matches!(e, Event::Pressed | Event::PickedUp | Event::Dropped { .. }));
        let emptied = boxed && nest.is_none();
        let changed = self.schedule.lost_crossing([width, bottom], d)
            && !signals
                .iter()
                .any(|e| matches!(e, Event::PickedUp | Event::Dropped { .. }));
        let mut leave = (lost || emptied || changed).then_some(cat_x);
        if held || changed {
            // The hand or a change of support decides.
        } else if self.flight.is_some()
            || matches!(
                self.state,
                State::Alarm | State::Spin | State::Dash | State::Leap | State::Climb
            )
        {
            match self.keep_hold(world, view, plow, lane_at) {
                Some(refuge::Way::Lost(x)) => leave = leave.or(Some(x)),
                Some(refuge::Way::Down(edge, x)) => self.schedule.climb_down(edge, x, surface),
                None => {}
            }
        } else if plow.running()
            && lane == Some(lane_at(cat_x).dock)
            && let Some((refuge, flight, held)) = {
                let under = lane_at(cat_x);
                let lanes = [under, lane_at(under.span[1] + 1.)];
                self.find_refuge(world, view, plow, lanes, cat_x)
            }
        {
            events[n] = Event::Flee(refuge);
            self.flight = Some(flight);
            n += 1;
            plow.hold_off(held);
        }
        let mut from = self.drawing.uniforms.anchor;
        let mut prev_slot = self.drawing.uniforms.slot;
        if leave.is_some() {
            // Bake in the last visible lift. The old slot can be reassigned
            // or spilled before this frame is drawn.
            from[1] -= if changed {
                self.drawing.contact.lift
            } else {
                self.drawing.lift(&self.bed, snow)
            };
            prev_slot = SLOTS as u32;
            self.landing = None;
        }
        let prev_dock = self.dock_span;
        let clip = *self.schedule.timing().clip(State::Land);
        let ground = match self.seat_in_box().filter(|_| leave.is_none()) {
            Some(seat) => [seat; 2],
            None => [floor, d.map_or(floor, |d| d.y)],
        };
        // She falls no faster than a snowball beside her.
        let distances = ground.map(|y| {
            let dy = (y - f64::from(from[1])) * size;
            if changed { dy.abs() } else { dy }
        });
        let leaping = matches!(self.state, State::Dash | State::Leap | State::Climb);
        if let Some(x) = leave {
            self.schedule.leave_edge(x, surface, distances);
        }
        let attention = self.check_attention(now, world, (visit, plow), &events[..n], seen, d);
        self.schedule.set_breath(self.drawing.breath());
        let frame = self.schedule.update_with_attention(
            now,
            input,
            &events[..n],
            Some(distances),
            attention,
        );
        let dive = self.flight.and_then(|flight| flight.diving(&frame));
        self.within_box = frame.boxed.map_or(0., |boxed| boxed.within);
        let drift = nest.map_or([0.; 2], |nest| nest.drift(self.within_box));
        let crossing = d.and_then(|d| frame.vault_height(floor - d.y));
        let target_y = match (crossing, dive, frame.boxed.zip(self.nest)) {
            (Some(height), _, _) => floor - height,
            (_, _, Some((boxed, nest))) => nest.y(boxed.rise) + drift[1],
            (_, Some(fall), _) => floor - fall.height,
            _ => d.filter(|_| frame.on_dock).map_or(floor, |d| d.y),
        } as f32;
        let carried = matches!(frame.state, State::Carried | State::Dangle);
        if frame.state == State::Land {
            let restarted = self.landing.is_some()
                && (signals.iter().any(|e| matches!(e, Event::Dropped { .. }))
                    || self.dock_y.is_some() && (!frame.on_dock || lowered));
            if restarted {
                if self
                    .landing
                    .is_some_and(|l| l.from_slot != prev_slot && l.progress < 1.)
                {
                    from[1] -= self.drawing.lift(&self.bed, snow);
                    prev_slot = SLOTS as u32;
                }
                self.landing = None;
            }
            let contact = clip.markers[0].0[frame.reduced as usize] as f32;
            let land = self.landing.get_or_insert(Landing {
                from,
                from_slot: prev_slot,
                from_dock: prev_dock,
                progress: 0.,
                curve_start: 0.,
                local_start: frame.local_ms as f32,
                fall_ms: CatTiming::fall_ms(distances[frame.on_dock as usize]) as f32,
                support_lost: !signals.iter().any(|e| matches!(e, Event::Dropped { .. })),
                leaping,
                reduced: frame.reduced,
            });
            land.advance(&frame, contact);
        } else {
            self.landing = None;
        }
        let dock = d.filter(|_| frame.on_dock && !carried);
        self.dock_y = dock.map(|d| d.y);
        if dock.is_none() || frame.state == State::Land || frame.boxed.is_some() {
            self.dock_top = f64::INFINITY;
        }
        if let Some(d) = dock {
            self.dock_span = world.dock_span();
            self.dock_top = self.dock_top.min(d.y);
        }
        let target = [(frame.x + drift[0]) as f32, target_y];
        let anchor = if carried {
            from
        } else {
            self.landing.map_or(target, |land| {
                land.at(target, world.screen.map(|v| v as f32))
            })
        };
        // The lift pose gradually sheds its coat. Keep the coverage uniform alive
        // until it finishes. A quick drag can skip straight to Land.
        let finished_lift = frame.state != State::Carried
            && (carried
                || self.state == State::Carried
                || signals.iter().any(|e| matches!(e, Event::PickedUp)));
        if finished_lift
            || dusting::clearing(self.state, self.stage)
                && !dusting::clearing(frame.state, frame.stage)
        {
            self.dusting.amount = 0;
        }
        if frame.state == State::Startled
            && self.state != State::Startled
            && signals
                .iter()
                .any(|e| matches!(e, Event::BallContact { .. }))
        {
            self.dusting.powder();
        }
        self.state = frame.state;
        self.stage = frame.stage;
        let grip = match frame.state {
            State::Alight if refuge::Grip::flown(&frame) == 1. => {
                self.flight = None;
                None
            }
            State::Leap | State::Climb | State::Alight => {
                let travel = |pose| self.drawing.travel(pose);
                let flight = self.flight.as_mut();
                flight.map(|flight| flight.grip(&frame, (plow, size), travel))
            }
            State::Alarm | State::Spin | State::Dash => None,
            _ => {
                self.flight = None;
                None
            }
        };
        // The purr goes on for longer, and she notices a ball in the middle of it.
        self.petting = frame.purr.is_none()
            && (frame.state == State::Petted
                || (self.petting || signals.iter().any(|e| matches!(e, Event::Petted)))
                    && matches!(frame.beat, Some((effects_core::cat::Beat::SleepSigh, _))));
        let swing = if carried {
            self.pendulum.angle_deg() as f32
        } else {
            let pitch = dive.map_or(0., |fall| frame.facing.sign() * fall.pitch.to_degrees());
            grip.map_or(pitch as f32, |grip| grip.turned(&frame))
        };
        let slot = if let Some(edge) = self.perch {
            PawSlot::Window(edge.id)
        } else if frame.on_dock || dive.is_some_and(|fall| fall.down == 0.) {
            PawSlot::Dock
        } else {
            PawSlot::Floor
        };
        let flying = crossing.is_some() || grip.is_some() || dive.is_some_and(|fall| fall.flying);
        let grounded = !carried && self.landing.is_none() && !flying && frame.boxed.is_none();
        let support = grounded.then_some(slot);
        if support != self.footfall_support {
            self.drawing.clear_footfalls();
            self.footfall_support = support;
        }
        self.behind_box = frame
            .boxed
            .map_or(carried && self.over_box, |boxed| boxed.behind);
        self.over_box &= carried;
        self.drawing.grip = grip;
        self.drawing.dive = dive.map(|fall| (fall, self.dock_span));
        self.drawing
            .update_with(&frame, anchor, self.landing, swing, self.dusting.fraction());
        if let Some(f) = frame.vault_progress() {
            let u = &mut self.drawing.uniforms;
            u.from_slot = u.slot;
            u.slot = if frame.on_dock { 0 } else { DOCK as u32 };
            u.land_t = f as f32;
            [u.from_dock_x0, u.from_dock_width] = world.dock_span();
        }
        if frame.boxed.is_some_and(|boxed| boxed.descends) {
            let u = &mut self.drawing.uniforms;
            u.slot = DOCK as u32;
            [u.from_dock_x0, u.from_dock_width] = self.dock_span;
        }
        self.covered = self.drawing.sheltered(seen, &self.bed, snow);
        // Ball contact can split a frame into several steps at different times.
        let dt = now.saturating_sub(self.heard_at) as f32 / 1000.;
        self.heard_at = now;
        let louder = if self.covered { -dt } else { dt };
        self.heard = (self.heard + louder / MUFFLED).clamp(0., 1.);
        if lost || self.drawing.count() == 0 {
            self.rest = None;
        } else {
            rest::update(
                &mut self.rest,
                &frame,
                now,
                support,
                &self.drawing,
                &mut self.pending_paws,
            );
        }
        if let Some(slot) = support {
            self.drawing.footfalls.drain(slot, &mut self.pending_paws);
        } else {
            self.drawing.clear_footfalls();
        }
        let window_slot = self.perch.map(|edge| edge.slot(snow));
        if let Some(slot) = window_slot {
            self.drawing.window_slot(slot, self.landing.is_some());
        }
        let descending = self
            .landing
            .is_some_and(|l| l.from_slot == SLOTS as u32 && l.progress < 1.);
        if (carried || descending) && self.drawing.preview_frame().is_some() {
            let edge = if carried {
                d.filter(|d| (d.x..=d.x + d.width).contains(&f64::from(anchor[0])))
            } else {
                d.filter(|_| frame.on_dock)
            };
            let (slot, base) = match self.nest.filter(|_| self.behind_box) {
                Some(nest) => (SLOTS, nest.seat()),
                None => edge.map_or((window_slot.unwrap_or(0), floor), |d| (DOCK, d.y)),
            };
            // Metal already takes over a share of the bed lift during Land.
            let lift = if self.bed.fresh(snow, slot) {
                self.bed.lift(&self.drawing.uniforms(), snow, slot as u32) / size as f32
            } else {
                0.
            };
            // A Dock or pile rising through the last pose must lift her over time.
            if !self
                .landing
                .is_some_and(|l| l.support_lost && l.from[1] > base as f32 - lift)
            {
                let remaining = lift - self.drawing.lift(&self.bed, snow);
                self.drawing
                    .keep_paws_above(base as f32 - remaining.max(0.));
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests;
