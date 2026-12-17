//! A resident advances only on the selected screen's snow frames.
use crate::{DOCK, Snow, character::Sprite};
use effects_core::{
    Rect,
    cat::{
        CatSchedule, CatTiming, Event, Facing, Frame, IdleSample, Input, Stage, State, Surface, art,
    },
    objects::{shelf, support_moved},
    plow::Plow,
    visit::Visit,
};

/// The primary display is first. A pause freezes the resident on its display.
pub fn display(displays: impl Iterator<Item = (f64, Option<Rect>)>) -> Option<usize> {
    let mut primary = None;
    for (i, (floor, dock)) in displays.enumerate() {
        primary.get_or_insert(i);
        if shelf(dock, floor).is_some() {
            return Some(i);
        }
    }
    primary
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

#[repr(C)]
pub struct Uniforms {
    pub anchor: [f32; 2],
    direction: f32,
    slot: u32,
    paws: [f32; 4],
    weights: [f32; 4],
    sprites: [Sprite; art::PARTS],
}

impl Default for Uniforms {
    fn default() -> Self {
        Self {
            anchor: [0.; 2],
            direction: 1.,
            slot: 0,
            paws: [0.; 4],
            weights: [0.; 4],
            sprites: [Sprite::default(); art::PARTS],
        }
    }
}

#[derive(Default)]
pub struct Drawing {
    pub uniforms: Uniforms,
    count: usize,
    held: Option<(State, Facing, bool)>,
}

impl Drawing {
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn update(&mut self, frame: &Frame<'_>, y: f32) {
        let u = &mut self.uniforms;
        u.anchor = [frame.x as f32, y];
        u.slot = if frame.on_dock { DOCK as u32 } else { 0 };
        let held = (frame.stage == Stage::Hold && frame.beat.is_none()).then_some((
            frame.state,
            frame.facing,
            frame.reduced,
        ));
        if held.is_some() && held == self.held {
            return;
        }
        self.held = held;
        let Some((pose, direction)) = sample(frame) else {
            return;
        };
        u.direction = direction;
        self.count = pose.parts().len();
        for (sprite, &part) in u.sprites.iter_mut().zip(pose.parts()) {
            *sprite = Sprite::new(part, art::TILES, [0.; 2], 1., [0.; 2], 0.);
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

fn sample(frame: &Frame<'_>) -> Option<(art::Pose, f32)> {
    let pose = |f: Frame<'_>| {
        art::sample(&f, 0.).or_else(|| {
            art::sample(
                &Frame {
                    state: State::Sit,
                    stage: Stage::Hold,
                    ..f
                },
                0.,
            )
        })
    };
    if let Some(p) = pose(*frame) {
        return Some((p, 1.));
    }
    // Temporary until the independent left-facing set ships.
    if frame.facing == Facing::Left {
        return pose(Frame {
            facing: Facing::Right,
            ..*frame
        })
        .map(|p| (p, -1.));
    }
    None
}

#[derive(Default)]
struct Passing {
    visit: bool,
    raised: bool,
    plow: bool,
}

impl Passing {
    fn events(&mut self, dock: bool, visit: &Visit, plow: &Plow, out: &mut [Event; 3]) -> usize {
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

pub struct Cat {
    schedule: CatSchedule,
    elapsed_ms: f64,
    passing: Passing,
    dock_y: Option<f64>,
    drop_from: f32,
    state: State,
    landing_ms: [f32; 2],
    hidden: bool,
    pub drawing: Drawing,
}

impl Cat {
    pub fn new(seed: u64, snow: &Snow, timing: CatTiming) -> Self {
        let [width, height] = snow.params().screen;
        let d = ledge(snow);
        let (left, span) = d.map_or((0., f64::from(width)), |d| (d.x, d.width));
        let x = left + timing.edge_margin + (span - 2. * timing.edge_margin) * 0.25;
        let land = timing.clip(State::Land);
        let landing_ms = [land.markers[0].0[0] as f32, land.duration[1] as f32];
        Self {
            landing_ms,
            schedule: CatSchedule::new(seed, x, timing),
            elapsed_ms: 0.,
            passing: Passing::default(),
            dock_y: d.map(|d| d.y),
            drop_from: height,
            state: State::Sit,
            hidden: false,
            drawing: Drawing::default(),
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
        let p = snow.params();
        let [width, floor] = p.screen.map(f64::from);
        let d = ledge(snow).filter(|d| {
            self.state != State::Land && self.dock_y.is_none_or(|y| !support_moved(true, d.y - y))
        });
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
        let mut events = [Event::HesperEnd; 3];
        let n = self
            .passing
            .events(self.dock_y.is_some(), visit, plow, &mut events);
        let frame = self
            .schedule
            .update(self.elapsed_ms.round() as u64, input, &events[..n]);
        self.elapsed_ms += f64::from(p.dt) * 1000.;
        let mut y = floor as f32;
        if let Some(d) = d.filter(|_| frame.on_dock) {
            self.dock_y.get_or_insert(d.y);
            y = d.y as f32;
        } else if self.dock_y.take().is_some() {
            self.drop_from = self.drawing.uniforms.anchor[1];
        }
        if frame.state == State::Land {
            let t = (frame.local_ms as f32 / self.landing_ms[frame.reduced as usize]).min(1.);
            let t = if frame.reduced {
                t * t * (3. - 2. * t)
            } else {
                t * t
            };
            y = self.drop_from + (y - self.drop_from) * t;
        }
        self.hidden = self.passing.visit
            && visit
                .greeting_span()
                .is_some_and(|[a, b]| frame.x + art::REACH > a && frame.x - art::REACH < b);
        self.state = frame.state;
        self.drawing.update(&frame, y);
        frame
    }
}

#[cfg(test)]
mod tests;
