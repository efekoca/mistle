//! A resident advances only on the selected screen's snow frames.
use crate::{COL_W, COLS, DOCK, Snow, character::Sprite};
use effects_core::{
    Rect,
    cat::{
        CatSchedule, CatTiming, Event, Facing, Frame, IdleSample, Input, Stage, State, Surface, art,
    },
    objects::{shelf, support_moved},
    plow::Plow,
    visit::Visit,
};

mod play;
use play::Bed;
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
    direction: f32,
    slot: u32,
    from_slot: u32,
    land_t: f32,
    from_dock_x0: f32,
    from_dock_width: f32,
    paws: [f32; 4],
    weights: [f32; 4],
    sprites: [Sprite; art::SPRITES],
}

impl Default for Uniforms {
    fn default() -> Self {
        Self {
            anchor: [0.; 2],
            direction: 1.,
            slot: 0,
            from_slot: 0,
            land_t: 1.,
            from_dock_x0: 0.,
            from_dock_width: 0.,
            paws: [0.; 4],
            weights: [0.; 4],
            sprites: [Sprite::default(); art::SPRITES],
        }
    }
}

#[derive(Default)]
pub struct Drawing {
    pub uniforms: Uniforms,
    count: usize,
    player: art::Player,
    contact: play::Contact,
    held: Option<(State, Facing, bool)>,
}

impl Drawing {
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn update(&mut self, frame: &Frame<'_>, y: f32) {
        self.update_with(frame, y, None);
    }

    fn update_with(&mut self, frame: &Frame<'_>, y: f32, landing: Option<(u32, f32, [f32; 2])>) {
        let u = &mut self.uniforms;
        let slot = if frame.on_dock { DOCK as u32 } else { 0 };
        u.anchor = [frame.x as f32, y];
        u.slot = slot;
        let (from_slot, land_t, from_dock) = landing.unwrap_or((slot, 1., [0.; 2]));
        u.from_slot = from_slot;
        u.land_t = land_t;
        u.from_dock_x0 = from_dock[0];
        u.from_dock_width = from_dock[1];
        let held = (frame.stage == Stage::Hold
            && frame.beat.is_none()
            && !matches!(frame.state, State::Petted | State::Stand))
        .then_some((frame.state, frame.facing, frame.reduced));
        if held.is_some() && held == self.held {
            return;
        }
        self.held = held;
        let Some((pose, direction)) = sample(&mut self.player, frame) else {
            return;
        };
        self.contact = play::Contact::new(&pose, frame.state);
        u.direction = direction;
        self.count = pose.parts().len();
        for (sprite, &part) in u.sprites.iter_mut().zip(pose.parts()) {
            *sprite = Sprite::new(part, art::TILES, [0.; 2], 1., [0.; 2], 0.);
        }
        if frame.state == State::Shake && !frame.reduced {
            for part in art::puff(frame.local_ms as f32 - art::PUFF as f32, 1.) {
                u.sprites[self.count] = Sprite::new(part, art::TILES, [0.; 2], 1., [0.; 2], 0.);
                self.count += 1;
            }
        }
        // Transfer load smoothly as a paw leaves the bed. A curl may hide all paws.
        u.weights = [0.; 4];
        for (i, [x, y]) in pose.contacts().enumerate() {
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

fn sample(player: &mut art::Player, frame: &Frame<'_>) -> Option<(art::Pose, f32)> {
    let snow = if frame.state == State::Shake || frame.stage == Stage::ClearSnow {
        1.
    } else {
        0.
    };
    if let Some(pose) = player.sample(frame, snow) {
        return Some((pose, 1.));
    }
    // Temporary until the independent left-facing set and turn ship.
    let right = Frame {
        facing: Facing::Right,
        ..*frame
    };
    let direction = if frame.facing == Facing::Left {
        -1.
    } else {
        1.
    };
    let pose = player.sample(&right, snow).or_else(|| {
        player.sample(
            &Frame {
                state: State::Sit,
                stage: Stage::Hold,
                beat: None,
                ..right
            },
            snow,
        )
    })?;
    Some((pose, direction))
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
    from_y: f32,
    from_slot: u32,
    from_dock: [f32; 2],
    progress: f32,
    curve_start: f32,
    local_start: f32,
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
    landing_ms: [f32; 2],
    hidden: bool,
    pub drawing: Drawing,
    bed: Bed,
    playing: bool,
}

impl Cat {
    pub fn new(seed: u64, snow: &Snow, timing: CatTiming) -> Self {
        let [width, height] = snow.params().screen;
        let d = ledge(snow);
        let (left, span) = d.map_or((0., f64::from(width)), |d| (d.x, d.width));
        let x = left + timing.edge_margin + (span - 2. * timing.edge_margin) * 0.25;
        let land = timing.clip(State::Land);
        let landing_ms = [land.markers[0].0[0] as f32, land.duration[1] as f32];
        let mut drawing = Drawing::default();
        drawing.uniforms.anchor = [x as f32, d.map_or(height, |d| d.y as f32)];
        drawing.uniforms.slot = if d.is_some() { DOCK as u32 } else { 0 };
        drawing.uniforms.from_slot = drawing.uniforms.slot;
        Self {
            landing_ms,
            schedule: CatSchedule::new(seed, x, timing),
            elapsed_ms: 0.,
            passing: Passing::default(),
            dock_y: d.map(|d| d.y),
            dock_span: dock_surface(snow),
            landing: None,
            state: State::Sit,
            hidden: false,
            bed: Bed::default(),
            playing: false,
            drawing,
        }
    }

    pub fn visible(&self) -> Option<&Drawing> {
        (!self.hidden && self.drawing.count != 0).then_some(&self.drawing)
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

    pub fn step(
        &mut self,
        snow: &Snow,
        idle: Option<IdleSample>,
        visit: &Visit,
        plow: &Plow,
    ) -> Frame<'_> {
        let now = self.elapsed_ms.round() as u64;
        self.elapsed_ms += f64::from(snow.params().dt) * 1000.;
        self.step_at(snow, idle, visit, plow, now, &[])
    }

    fn step_at(
        &mut self,
        snow: &Snow,
        idle: Option<IdleSample>,
        visit: &Visit,
        plow: &Plow,
        now: u64,
        signals: &[Event],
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
        let mut events = [Event::HesperEnd; 8];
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
        events[n..n + signals.len()].copy_from_slice(signals);
        n += signals.len();
        let prev_y = self.drawing.uniforms.anchor[1];
        let prev_slot = self.drawing.uniforms.slot;
        let prev_dock = self.dock_span;
        let frame = self.schedule.update(now, input, &events[..n]);
        let target_y = d.filter(|_| frame.on_dock).map_or(floor, |d| d.y) as f32;
        if frame.state == State::Land {
            let land = self.landing.get_or_insert(Landing {
                from_y: prev_y,
                from_slot: prev_slot,
                from_dock: prev_dock,
                progress: 0.,
                curve_start: 0.,
                local_start: frame.local_ms as f32,
                reduced: frame.reduced,
            });
            // Re-anchor when Reduce Motion toggles mid-landing so progress never steps backward.
            if land.reduced != frame.reduced {
                land.curve_start = land.progress;
                land.local_start = frame.local_ms as f32;
                land.reduced = frame.reduced;
            }
            let span = self.landing_ms[frame.reduced as usize] - land.local_start;
            let s = if span <= 0. {
                1.
            } else {
                ((frame.local_ms as f32 - land.local_start) / span).clamp(0., 1.)
            };
            let ease = if frame.reduced {
                s * s * (3. - 2. * s)
            } else {
                s * s
            };
            land.progress = (land.curve_start + (1. - land.curve_start) * ease).max(land.progress);
        } else {
            self.landing = None;
        }
        if let Some(d) = d.filter(|_| frame.on_dock) {
            self.dock_span = dock_surface(snow);
            if frame.state == State::Land || self.dock_y.is_none_or(|y| d.y < y) {
                self.dock_y = Some(d.y);
            }
        } else {
            self.dock_y = None;
        }
        let (y, blend) = if let Some(land) = self.landing {
            (
                land.from_y + (target_y - land.from_y) * land.progress,
                Some((land.from_slot, land.progress, land.from_dock)),
            )
        } else {
            (target_y, None)
        };
        self.hidden = self.passing.visit
            && visit
                .greeting_span()
                .is_some_and(|[a, b]| frame.x + art::REACH > a && frame.x - art::REACH < b);
        self.state = frame.state;
        self.drawing.update_with(&frame, y, blend);
        frame
    }
}

#[cfg(test)]
mod tests;
