//! A resident advances only on the selected screen's snow frames.
use crate::{COL_W, COLS, DOCK, SLOTS, Snow};
use effects_core::{
    Rect,
    cat::{
        CatSchedule, CatTiming, Event, Facing, Frame, IdleSample, Input, Stage, State, Surface, art,
    },
    objects::{play::View, shelf, support_moved},
    plow::Plow,
    rig::puppet::{DeformedVertex, MeshBuffer},
    visit::Visit,
};

pub mod atlas;
mod bed;
mod carry;
mod dusting;
mod play;
use bed::Bed;
pub use bed::BedFrame;
pub use play::Play;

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

fn ledge(snow: &Snow) -> Option<Rect> {
    let [width, height] = snow.params().screen.map(f64::from);
    let mut d = shelf(snow.dock(), height)?;
    let right = (d.x + d.width).min(width);
    d.x = d.x.max(0.);
    d.width = right - d.x;
    (d.width >= 2. * art::REACH && (52. ..=height).contains(&d.y)).then_some(d)
}

fn dock_surface(snow: &Snow) -> [f32; 2] {
    snow.dock().map_or([0.; 2], |d| {
        [d.x as f32, (d.width as f32).min(COLS as f32 * COL_W)]
    })
}

#[repr(C)]
pub struct Uniforms {
    pub anchor: [f32; 2],
    slot: u32,
    from_slot: u32,
    land_t: f32,
    from_dock_x0: f32,
    from_dock_width: f32,
    dusting: f32,
    paws: [f32; 4],
    weights: [f32; 4],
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

pub struct Drawing {
    pub uniforms: Uniforms,
    count: usize,
    mesh: MeshBuffer,
    player: art::Player,
    carried_paws: [Option<[f32; 2]>; 4],
    contact: play::Contact,
    held: Option<(State, Facing, bool)>,
    snow_bounds: [Rect; 2],
    #[cfg(test)]
    samples: usize,
    parts: [Option<effects_core::objects::CatPart>; 3],
}

impl Default for Drawing {
    fn default() -> Self {
        Self {
            uniforms: Uniforms::default(),
            count: 0,
            mesh: MeshBuffer::with_capacity(
                art::puppet::CAT_MAX_VERTICES,
                art::puppet::CAT_MAX_INDICES,
            ),
            player: art::Player::default(),
            carried_paws: [None; 4],
            contact: play::Contact::default(),
            held: None,
            snow_bounds: [Rect::default(); 2],
            #[cfg(test)]
            samples: 0,
            parts: [None; 3],
        }
    }
}

impl Drawing {
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn vertices(&self) -> &[DeformedVertex] {
        &self.mesh.vertices
    }

    pub fn indices(&self) -> &[u16] {
        &self.mesh.indices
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
        u.slot = if matches!(frame.state, State::Carried | State::Dangle) {
            SLOTS as u32
        } else if frame.on_dock {
            DOCK as u32
        } else {
            0
        };
        u.from_slot = landing.map_or(u.slot, |l| l.from_slot);
        u.land_t = landing.map_or(1., |l| l.progress);
        [u.from_dock_x0, u.from_dock_width] = landing.map_or([0.; 2], |l| l.from_dock);
        let held = (frame.stage == Stage::Hold
            && swing == 0.
            && frame.beat.is_none()
            && !matches!(frame.state, State::Petted | State::Stand))
        .then_some((frame.state, frame.facing, frame.reduced));
        if held.is_some() && held == self.held {
            return;
        }
        self.held = held;
        #[cfg(test)]
        {
            self.samples += 1;
        }
        // Only the authored envelope belongs to the pose. The live coverage
        // changes even when every joint (and the cached blend source) is still.
        let fall_ms = landing.map_or(160.0, |l| l.fall_ms);
        let Some(pose) = self.player.sample_with_fall(frame, 1., fall_ms) else {
            self.count = 0;
            self.mesh.clear();
            return;
        };
        if frame.stage == Stage::Hold {
            self.snow_bounds = dusting::bounds(&pose);
        }
        self.contact = play::Contact::new(&pose, frame.state);
        self.parts = carry::parts(&pose);
        let rotate = carry::Swing::new(&pose, swing);
        let swing_arg =
            (swing != 0.).then(|| (pose.sockets("carry").next().expect("lift grip"), swing));
        let split = pose.deform(swing_arg, &mut self.mesh);
        self.player.record_swing(swing_arg);
        self.count = pose.parts().len();
        if self.contact.insert.is_some() {
            self.contact.insert = split;
        }
        if frame.state == State::Shake {
            let emitted = art::Pose::append_shake_snow_meshes(
                frame.facing,
                frame.local_ms as f32,
                amount,
                frame.reduced,
                &mut self.mesh,
            );
            self.count += emitted;
        }
        debug_assert!(self.mesh.vertices.len() <= art::puppet::CAT_MAX_VERTICES);
        debug_assert!(self.mesh.indices.len() <= art::puppet::CAT_MAX_INDICES);
        // Transfer load smoothly as a paw leaves the bed. A curl may hide all paws.
        u.weights = [0.; 4];
        self.carried_paws.fill(None);
        for (i, [x, y]) in pose.contacts().enumerate() {
            if u.slot == SLOTS as u32 {
                self.carried_paws[i] = Some(rotate.point([x, y]));
            }
            u.paws[i] = x;
            u.weights[i] = (1. + y).clamp(0., 1.);
        }
        let total: f32 = u.weights.iter().sum();
        if total > 0. {
            u.weights = u.weights.map(|w| w / total);
        } else {
            u.paws[0] = 0.;
            u.weights[0] = 1.;
        }
    }
}

#[derive(Default)]
struct Passing {
    visit: bool,
    raised: bool,
    plow: bool,
}

impl Passing {
    fn events(&mut self, dock: bool, visit: &Visit, plow: &Plow, out: &mut [Event]) -> usize {
        let visiting = visit.on_dock() == Some(dock);
        let raised = visiting && visit.lantern_raised();
        let plowing = plow.on_dock() == Some(dock);
        let mut n = 0;
        if visiting != self.visit {
            out[n] = if visiting {
                Event::HesperStart
            } else {
                Event::HesperEnd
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
        self.visit = visiting;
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
    reduced: bool,
}

pub struct Cat {
    schedule: CatSchedule,
    elapsed_ms: f64,
    passing: Passing,
    dock_y: Option<f64>,
    /// Last Dock `[x0, width]` while perched on it, so a landing after Dock
    /// disappearance can still blend from the held Dock snow pile.
    dock_span: [f32; 2],
    landing: Option<Landing>,
    state: State,
    stage: Stage,
    dusting: dusting::Dusting,
    hidden: bool,
    pub drawing: Drawing,
    bed: Bed,
    needs_bed: bool,
    pendulum: carry::Pendulum,
    petting: bool,
}

impl Cat {
    pub fn new(seed: u64, snow: &Snow, timing: CatTiming) -> Self {
        let [width, height] = snow.params().screen;
        let d = ledge(snow);
        let (left, span) = d.map_or((0., f64::from(width)), |d| (d.x, d.width));
        let x = left + timing.edge_margin + (span - 2. * timing.edge_margin) * 0.25;
        let mut drawing = Drawing::default();
        drawing.uniforms.anchor = [x as f32, d.map_or(height, |d| d.y as f32)];
        drawing.uniforms.slot = if d.is_some() { DOCK as u32 } else { 0 };
        drawing.uniforms.from_slot = drawing.uniforms.slot;
        Self {
            dusting: dusting::Dusting::new(timing.snow_fill),
            schedule: CatSchedule::new(seed, x, timing),
            elapsed_ms: 0.,
            passing: Passing::default(),
            dock_y: d.map(|d| d.y),
            dock_span: dock_surface(snow),
            landing: None,
            state: State::Sit,
            stage: Stage::Hold,
            hidden: false,
            bed: Bed::default(),
            needs_bed: false,
            pendulum: carry::Pendulum::default(),
            petting: false,
            drawing,
        }
    }

    pub fn visible(&self) -> Option<&Drawing> {
        (!self.hidden && self.drawing.count() != 0).then_some(&self.drawing)
    }

    pub fn space(&self) -> Rect {
        let [x, y] = self.drawing.uniforms.anchor.map(f64::from);
        let reach = art::REACH
            + if self.state == State::Walk {
                art::CYCLE
            } else {
                0.
            };
        Rect::new(x - reach, y - 52., 2. * reach, 52.)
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
        self.step_at(
            snow,
            idle,
            (visit, plow),
            now,
            &[],
            View {
                windows: &[],
                dock: snow.dock(),
                fade: None,
            },
        )
    }

    fn step_at(
        &mut self,
        snow: &Snow,
        idle: Option<IdleSample>,
        (visit, plow): (&Visit, &Plow),
        now: u64,
        signals: &[Event],
        view: View<'_>,
    ) -> Frame<'_> {
        let p = snow.params();
        let [width, floor] = p.screen.map(f64::from);
        let d = ledge(snow);
        let surface = Surface {
            floor: [0., width],
            dock: d.map(|d| [d.x, d.x + d.width]),
            turn_margin: art::REACH,
        };
        let input = Input {
            surface,
            idle,
            reduced: snow.reduce_motion,
        };
        let mut events = [Event::HesperEnd; 9];
        let mut n = self
            .passing
            .events(self.dock_y.is_some(), visit, plow, &mut events);
        if let Some(d) = d
            && let Some(prev_y) = self.dock_y
            && d.y > prev_y
            && support_moved(true, d.y - prev_y)
        {
            events[n] = Event::SupportLowered;
            n += 1;
        }
        if let Some(event) = self.collect_snow(now, snow, view) {
            events[n] = event;
            n += 1;
        }
        events[n..n + signals.len()].copy_from_slice(signals);
        n += signals.len();
        let from = self.drawing.uniforms.anchor;
        let prev_slot = self.drawing.uniforms.slot;
        let prev_dock = self.dock_span;
        let clip = *self.schedule.timing().clip(State::Land);
        let distances = [floor, d.map_or(floor, |d| d.y)].map(|y| y - f64::from(from[1]));
        let frame = self
            .schedule
            .update_with_drop(now, input, &events[..n], Some(distances));
        let target_y = d.filter(|_| frame.on_dock).map_or(floor, |d| d.y) as f32;
        let carried = matches!(frame.state, State::Carried | State::Dangle);
        if frame.state == State::Land {
            let contact = clip.markers[0].0[0] as f32;
            let land = self.landing.get_or_insert(Landing {
                from,
                from_slot: prev_slot,
                from_dock: prev_dock,
                progress: 0.,
                curve_start: 0.,
                local_start: frame.local_ms as f32,
                fall_ms: CatTiming::fall_ms(distances[frame.on_dock as usize]) as f32,
                reduced: frame.reduced,
            });
            land.advance(&frame, contact, clip.duration);
        } else {
            self.landing = None;
        }
        if let Some(d) = d.filter(|_| frame.on_dock && !carried) {
            self.dock_span = dock_surface(snow);
            if frame.state == State::Land || self.dock_y.is_none_or(|y| d.y < y) {
                self.dock_y = Some(d.y);
            }
        } else {
            self.dock_y = None;
        }
        let target = [frame.x as f32, target_y];
        let anchor = if carried {
            from
        } else if let Some(land) = self.landing {
            std::array::from_fn(|i| land.from[i] + (target[i] - land.from[i]) * land.progress)
        } else {
            target
        };
        let reach = art::reach(frame.facing);
        self.hidden = !carried
            && self.passing.visit
            && visit
                .greeting_span()
                .is_some_and(|[a, b]| frame.x + reach > a && frame.x - reach < b);
        if carried
            || signals.iter().any(|e| matches!(e, Event::PickedUp))
            || dusting::clearing(self.state, self.stage)
                && !dusting::clearing(frame.state, frame.stage)
        {
            self.dusting.amount = 0;
        }
        self.state = frame.state;
        self.stage = frame.stage;
        self.petting = frame.state == State::Petted
            || (self.petting || signals.iter().any(|e| matches!(e, Event::Petted)))
                && matches!(frame.beat, Some((effects_core::cat::Beat::SleepSigh, _)));
        let swing = if frame.state == State::Dangle {
            self.pendulum.angle_deg() as f32
        } else {
            0.
        };
        self.drawing
            .update_with(&frame, anchor, self.landing, swing, self.dusting.fraction());
        frame
    }
}

#[cfg(test)]
mod tests;
