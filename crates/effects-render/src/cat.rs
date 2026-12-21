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
mod attention;
mod bed;
mod carry;
mod dusting;
mod frames;
mod perch;
pub use frames::FrameSet;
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
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PawPrints {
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
        self.items = [None; 4];
        self.len = 0;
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
struct Footfalls {
    lifted: [bool; 4],
    facing: Option<Facing>,
    recent: [f32; 4],
    recent_len: usize,
}

impl Footfalls {
    fn clear_state(&mut self) {
        self.lifted = [false; 4];
        self.facing = None;
    }

    fn clear_all(&mut self) {
        self.clear_state();
        self.recent_len = 0;
    }

    fn record(&mut self, x: f32) {
        if self.recent_len < self.recent.len() {
            self.recent[self.recent_len] = x;
            self.recent_len += 1;
        }
    }
}

pub struct Drawing {
    pub uniforms: Uniforms,
    count: usize,
    mesh: MeshBuffer,
    player: art::Player,
    frames: Option<FrameSet>,
    carried_paws: [Option<[f32; 2]>; 4],
    footfalls: Footfalls,
    contact: play::Contact,
    held: Option<(State, Facing, bool, u64)>,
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
            frames: None,
            carried_paws: [None; 4],
            footfalls: Footfalls::default(),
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
    pub(super) fn clear_footfalls(&mut self) {
        self.footfalls.clear_all();
    }

    pub(super) fn take_footfalls(&mut self) -> ([f32; 4], usize) {
        let len = std::mem::take(&mut self.footfalls.recent_len);
        (self.footfalls.recent, len)
    }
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
        if self.frames.is_some() && self.sample_frame(frame, swing, landing) {
            return;
        }
        let held = (frame.stage == Stage::Hold
            && swing == 0.
            && frame.beat.is_none()
            && !matches!(frame.state, State::Petted | State::Stand))
        .then(|| {
            // Quiet breathing moves the back by a fraction of a point. Reuse
            // the mesh between small steps even on high-refresh displays.
            let tick = if frame.state == State::Sleep && !frame.reduced {
                frame.local_ms as u64 / 80
            } else {
                0
            };
            (frame.state, frame.facing, frame.reduced, tick)
        });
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
        let u = &mut self.uniforms;
        u.weights = [0.; 4];
        self.carried_paws.fill(None);
        if u.slot != SLOTS as u32
            && let Some(support) = pose.resting_support()
        {
            // Keep the GPU and the CPU hit / snow tests on the same snow columns.
            for (i, (x, load)) in support.into_iter().enumerate() {
                u.paws[i] = x;
                u.weights[i] = load;
            }
            return;
        }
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
    plow_near: bool,
}

/// Lead distance in points ahead of the cat at which an approaching snowplow triggers a reaction.
const PLOW_NOTICE_LEAD: f64 = 95.0;
/// Trailing margin in points so a cat dropped right beside a moving plow can still react.
const PLOW_NOTICE_TRAIL: f64 = 40.0;

impl Passing {
    fn events(
        &mut self,
        lane: Option<bool>,
        cat_x: f64,
        visit: &Visit,
        plow: &Plow,
        out: &mut [Event],
    ) -> usize {
        let visiting = lane.is_some() && visit.on_dock() == lane;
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
        if raised && !self.raised {
            out[n] = Event::LanternRaised;
            n += 1;
        }
        if plowing != self.plow {
            out[n] = Event::PlowPassing(plowing);
            n += 1;
        }
        if plowing {
            if !self.plow_near
                && let Some(bounds) = plow.bounds()
            {
                let tip = bounds.x + bounds.width - f64::from(effects_core::plow::BLADE_RUNOUT);
                if tip >= cat_x - PLOW_NOTICE_LEAD && bounds.x <= cat_x + PLOW_NOTICE_TRAIL {
                    out[n] = Event::PlowNear;
                    n += 1;
                    self.plow_near = true;
                }
            }
        } else {
            self.plow_near = false;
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
    support_lost: bool,
    reduced: bool,
}

pub struct Cat {
    schedule: CatSchedule,
    elapsed_ms: f64,
    passing: Passing,
    window_perches: bool,
    perch: Option<perch::Perch>,
    closed_window: Option<u32>,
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
    // Pointer height before the feet push the visible body off the floor.
    grip_y: f64,
    petting: bool,
    attention: attention::Attention,
    footfall_support: Option<PawSlot>,
    pending_paws: PawPrints,
    snowing: Option<bool>,
    snowfall_stopped: bool,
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
            window_perches: false,
            perch: None,
            closed_window: None,
            dock_y: d.map(|d| d.y),
            dock_span: dock_surface(snow),
            landing: None,
            state: State::Sit,
            stage: Stage::Hold,
            hidden: false,
            bed: Bed::default(),
            needs_bed: false,
            pendulum: carry::Pendulum::default(),
            grip_y: 0.,
            petting: false,
            attention: attention::Attention::default(),
            footfall_support: None,
            pending_paws: PawPrints::default(),
            snowing: None,
            snowfall_stopped: false,
            drawing,
        }
    }

    pub fn notify_snowfall_stopped(&mut self) {
        self.snowing = Some(false);
        self.snowfall_stopped = true;
        self.schedule.cancel_pending_snow_watch();
    }

    pub fn take_paw_prints(&mut self) -> PawPrints {
        self.pending_paws.take()
    }

    pub fn set_local_hour(&mut self, hour: u8) {
        self.schedule.set_local_hour(hour);
    }

    pub fn visible(&self) -> Option<&Drawing> {
        (!self.hidden && self.drawing.count() != 0).then_some(&self.drawing)
    }

    pub fn space(&self) -> Rect {
        let [x, y] = self.drawing.uniforms.anchor.map(f64::from);
        let timing = self.schedule.timing();
        let reach = art::REACH
            + match self.state {
                State::Walk => timing.cycle_distance,
                State::Start | State::Stop => timing.ramp_distance,
                _ => 0.,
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
        let p = snow.params();
        let [x, y, w, h] = p.fade_rect.map(f64::from);
        self.step_at(
            snow,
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
        self.bed.slots().into_iter().any(|slot| {
            p.surface[slot].width > 0.
                && self.bed.fresh(snow, slot)
                && f64::from(self.bed.snow_top(p, slot, head[0] as f32)) <= head[1]
        })
    }

    fn check_attention(
        &mut self,
        now: u64,
        snow: &Snow,
        (visit, plow): (&Visit, &Plow),
        events: &[Event],
        view: View<'_>,
        dock: Option<Rect>,
    ) -> Option<f32> {
        let p = snow.params();
        let screen = p.screen.map(f64::from);
        let pointer = snow
            .pointer
            .map(|(_, at)| at)
            .filter(|[x, y]| x.is_finite() && y.is_finite());
        let idle = |waiting_first_frame| attention::Sample {
            now_ms: now,
            screen,
            pointer,
            head: None,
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
                        | Event::SnowAccumulated
                        | Event::SupportLowered
                        | Event::Pause
                )
            })
        };
        if self.drawing.frames.is_none()
            || snow.reduce_motion
            || self.hidden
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
        let head_clear = !visit.bounds().is_some_and(|r| r.contains(head))
            && !plow.bounds().is_some_and(|r| r.contains(head))
            && !self.head_buried(snow, head)
            && view.visible(head);
        let pointer_visible = head_clear
            && pointer.is_some_and(|at| {
                attention::in_target(at, head, screen)
                    && !visit.bounds().is_some_and(|r| r.contains(at))
                    && !plow.bounds().is_some_and(|r| r.contains(at))
                    && view.visible(at)
            });
        self.attention.step(attention::Sample {
            now_ms: now,
            screen,
            pointer,
            head: Some(head),
            waiting_first_frame: false,
            pointer_visible,
            eligible: head_clear,
        })
    }

    fn step_at(
        &mut self,
        snow: &Snow,
        idle: Option<IdleSample>,
        (visit, plow): (&Visit, &Plow),
        now: u64,
        signals: &[Event],
        mut view: View<'_>,
    ) -> Frame<'_> {
        let p = snow.params();
        let [width, bottom] = p.screen.map(f64::from);
        let mut lost = false;
        if let Some(edge) = self.perch
            && !signals.iter().any(|e| matches!(e, Event::Dropped { .. }))
        {
            self.perch = self.follow_window(snow, view, edge);
            lost = self.perch.is_none();
        }
        let d = ledge(snow).filter(|_| self.perch.is_none());
        let floor = self.perch.map_or(bottom, |edge| edge.y());
        if self.skips_drag_fade() {
            view.fade = None;
        }
        let surface = Surface {
            floor: self.perch.map_or([0., width], |edge| edge.span),
            dock: d.map(|d| [d.x, d.x + d.width]),
            turn_margin: art::REACH,
        };
        let input = Input {
            surface,
            idle,
            reduced: snow.reduce_motion,
        };
        let mut events = [Event::HesperEnd; 16];
        let cat_x = f64::from(self.drawing.uniforms.anchor[0]);
        let lane = self.perch.is_none().then_some(self.dock_y.is_some());
        let mut n = self.passing.events(lane, cat_x, visit, plow, &mut events);
        let now_snowing = p.count > 0;
        let was_snowing = self.snowing.replace(now_snowing);
        let stopped = std::mem::take(&mut self.snowfall_stopped);
        if was_snowing == Some(false) && now_snowing {
            events[n] = Event::SnowfallStarted;
            n += 1;
        } else if (was_snowing == Some(true) || stopped) && !now_snowing {
            events[n] = Event::SnowfallStopped;
            n += 1;
        }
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
        let mut from = self.drawing.uniforms.anchor;
        let mut prev_slot = self.drawing.uniforms.slot;
        if lost {
            // Bake in the last visible lift. The old slot can be reassigned
            // or spilled before this frame is drawn.
            from[1] -= self.bed.cat_lift(&self.drawing.uniforms, snow);
            prev_slot = SLOTS as u32;
            self.landing = None;
        }
        let prev_dock = self.dock_span;
        let clip = *self.schedule.timing().clip(State::Land);
        let distances = [floor, d.map_or(floor, |d| d.y)].map(|y| y - f64::from(from[1]));
        if lost {
            self.schedule.leave_edge(cat_x, surface, distances);
        }
        let attention = self.check_attention(now, snow, (visit, plow), &events[..n], view, d);
        let frame = self.schedule.update_with_attention(
            now,
            input,
            &events[..n],
            Some(distances),
            attention,
        );
        let target_y = d.filter(|_| frame.on_dock).map_or(floor, |d| d.y) as f32;
        let carried = matches!(frame.state, State::Carried | State::Dangle);
        if frame.state == State::Land {
            let contact = if frame.reduced && self.drawing.frames.is_none() {
                clip.duration[1] as f32
            } else {
                clip.markers[0].0[frame.reduced as usize] as f32
            };
            let land = self.landing.get_or_insert(Landing {
                from,
                from_slot: prev_slot,
                from_dock: prev_dock,
                progress: 0.,
                curve_start: 0.,
                local_start: frame.local_ms as f32,
                fall_ms: CatTiming::fall_ms(distances[frame.on_dock as usize]) as f32,
                support_lost: !signals.iter().any(|e| matches!(e, Event::Dropped { .. })),
                reduced: frame.reduced,
            });
            land.advance(&frame, contact);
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
        self.state = frame.state;
        self.stage = frame.stage;
        self.petting = frame.state == State::Petted
            || (self.petting || signals.iter().any(|e| matches!(e, Event::Petted)))
                && matches!(frame.beat, Some((effects_core::cat::Beat::SleepSigh, _)));
        let swing = if frame.state == State::Dangle
            || frame.state == State::Carried && self.drawing.frames.is_some()
        {
            self.pendulum.angle_deg() as f32
        } else {
            0.
        };
        let slot = if let Some(edge) = self.perch {
            PawSlot::Window(edge.id)
        } else if frame.on_dock {
            PawSlot::Dock
        } else {
            PawSlot::Floor
        };
        let support = (!carried && !self.hidden && self.landing.is_none()).then_some(slot);
        if support != self.footfall_support {
            self.drawing.clear_footfalls();
            self.footfall_support = support;
        }
        self.drawing
            .update_with(&frame, anchor, self.landing, swing, self.dusting.fraction());
        if let Some(slot) = support {
            let (xs, count) = self.drawing.take_footfalls();
            for &x in &xs[..count] {
                self.pending_paws.push(PawPrint { x, slot });
            }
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
            let (slot, base) = edge.map_or((window_slot.unwrap_or(0), floor), |d| (DOCK, d.y));
            let u = &self.drawing.uniforms;
            // Metal already takes over a share of the bed lift during Land.
            let remaining = if self.bed.fresh(snow, slot) {
                self.bed.lift(u, snow, slot as u32) - self.bed.cat_lift(u, snow)
            } else {
                0.
            };
            self.drawing
                .keep_paws_above(base as f32 - remaining.max(0.));
        }
        frame
    }
}

#[cfg(test)]
fn captures() -> std::path::PathBuf {
    std::env::var_os("MISTLE_CAT_CAPTURES").map_or_else(
        || std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/art/cat-3d"),
        Into::into,
    )
}

#[cfg(test)]
mod tests;
