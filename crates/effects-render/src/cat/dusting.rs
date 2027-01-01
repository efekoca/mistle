use super::*;
use crate::shatter::Loose;
use effects_core::{DEFAULT_DENSITY, DENSITIES};

const SHED_MS: u64 = 4_000;
// The last of a full coat comes off as the cat rubs its cheek on the ball.
const HUG_SHED_MS: u64 = 3_000;
const RUN_SHED_MS: u64 = 900;

pub(super) struct Dusting {
    last_ms: u64,
    // Flake-milliseconds keep the accumulation clock independent of frame rate and power changes.
    pub(super) amount: u64,
    full: u64,
    loose: f64,
    serial: u64,
}

impl Dusting {
    pub(super) fn new(fill_ms: u64) -> Self {
        Self {
            last_ms: 0,
            loose: 0.,
            serial: 0,
            amount: 0,
            full: fill_ms.max(1) * u64::from(DENSITIES[DEFAULT_DENSITY].1.flakes),
        }
    }

    /// A snowball leaves part of a coat behind.
    pub(super) fn powder(&mut self) {
        self.amount = (self.amount + self.full * 2 / 5).min(self.full);
    }

    pub(super) fn fraction(&self) -> f32 {
        if self.amount == 0 {
            return 0.;
        }
        self.amount as f32 / self.full as f32
    }
}

impl Cat {
    pub(super) fn collect_snow(&mut self, now: u64, snow: &Snow, view: View<'_>) -> Option<Event> {
        let d = &mut self.dusting;
        let dt = now.saturating_sub(d.last_ms);
        d.last_ms = now;
        if dt == 0 {
            return None;
        }
        if let Some(shed_ms) = shed_ms(self.state) {
            let shed = (u128::from(dt) * u128::from(d.full)).div_ceil(u128::from(shed_ms));
            d.amount = d
                .amount
                .saturating_sub(u64::try_from(shed).unwrap_or(u64::MAX));
            return None;
        }
        let flakes = snow.falling();
        if flakes == 0
            || self.schedule.in_box()
            || d.amount == d.full
            || self.stage != Stage::Hold
            || !matches!(
                self.state,
                State::Sit | State::Loaf | State::SitFront | State::Stand | State::Sleep
            )
            || self.drawing.sheltered(view, &self.bed, snow)
        {
            return None;
        }
        d.amount = (d.amount + dt * u64::from(flakes)).min(d.full);
        if d.amount == d.full {
            Some(Event::SnowAccumulated)
        } else if self.state == State::Sit && self.drawing.frames.is_some() {
            Some(Event::FallingSnow)
        } else {
            None
        }
    }
}

impl Drawing {
    pub(super) fn sheltered(&self, view: View<'_>, bed: &Bed, snow: &Snow) -> bool {
        if self.count() == 0 {
            return true;
        }
        if view.windows.is_empty() && view.fade.is_none() {
            return false;
        }
        let u = &self.uniforms;
        let [x, y] = u.anchor.map(f64::from);
        // Never request a readback just for exposure. Without one, include the
        // whole possible lift above the floor (22 - 6) or Dock (12 - 3.6).
        let (lift, margin) = if bed.fresh(snow, u.slot as usize) {
            (f64::from(self.lift(bed, snow)), 0.)
        } else {
            let most = if u.slot == 0 { 16. } else { 8.4 };
            (0., most / self.size.0)
        };
        let [head, back] = self
            .snow_bounds
            .map(|r| Rect::new(x + r.x, y + r.y - lift - margin, r.width, r.height + margin));
        let covers = |r: Rect| r.intersects(&head) || r.intersects(&back);
        view.fade.is_some_and(covers) || view.windows.iter().any(|w| covers(w.frame))
    }
}

/// How long a full coat lasts in motion.
fn shed_ms(state: State) -> Option<u64> {
    match state {
        State::Start | State::Walk | State::Stop => Some(SHED_MS),
        State::Hug => Some(HUG_SHED_MS),
        State::Spin | State::Dash | State::Leap | State::Climb | State::Alight => Some(RUN_SHED_MS),
        State::Hop | State::HopOut | State::Vault => Some(RUN_SHED_MS),
        _ => None,
    }
}

pub(super) fn clearing(state: State, stage: Stage) -> bool {
    state == State::Shake || stage == Stage::ClearSnow
}

#[derive(Default)]
pub(super) struct Release {
    centers: [[f32; 2]; 2],
    pub(super) remaining: f32,
    speed: f64,
    age: f64,
}

impl Release {
    pub(super) fn new(
        frame: &Frame<'_>,
        timing: &CatTiming,
        amount: f32,
        centers: [[f32; 2]; 2],
    ) -> Self {
        let ms = frame.local_ms;
        let mut release = Self {
            centers,
            remaining: 1.,
            ..Default::default()
        };
        if frame.state == State::Shake && !frame.reduced {
            // Crown reversals in the rig's 144-part cycle. The outer third of
            // the mask threshold contains only a few late-arriving grains.
            let frame_ms = timing.clip(State::Shake).duration[0] as f64 / 144.;
            let phase = ms / frame_ms;
            for (turn, left, speed) in [
                (82., 0., -105.),
                (69., 0.073, 132.),
                (57., 0.107, -155.),
                (46., 0.153, 187.),
                (34., 0.25, -216.),
                (23., 0.41, 206.),
                (16., 0.69, 0.),
            ] {
                if phase >= turn {
                    release.remaining = left / amount.max(0.69);
                    release.speed = speed * frame.facing.sign();
                    release.age = (ms - turn * frame_ms) / 1000.;
                    break;
                }
            }
        } else {
            release.remaining = match (frame.state, frame.stage) {
                (_, Stage::ClearSnow) => 1. - ms / timing.snow_clear as f64,
                (State::Shake, _) => 1. - ms / 490.,
                (State::Carried, _) => 1. - ms / 550.,
                _ => 1.,
            }
            .clamp(0., 1.) as f32;
            if frame.state == State::Carried && !frame.reduced {
                release.remaining *= release.remaining;
            }
        }
        release
    }
}

// cat_vertex and cat_snow at the mask's native 2x resolution. Red is
// premultiplied arrival, green and blue affect only the facet lighting.
const EDGE: f32 = 0.35 / 3.;
fn front(amount: f32) -> f32 {
    (0.25 * (8. * amount).min(1.) + amount * (0.48 + 0.27 * amount)) * (1. + EDGE)
}

impl Cat {
    pub(crate) fn coat(&self) -> (f32, [f32; 2]) {
        let d = &self.drawing;
        let amount = if d.count() < 2 {
            0.
        } else {
            d.uniforms.dusting * d.release.remaining
        };
        (amount, d.uniforms().anchor)
    }

    pub(crate) fn shed(
        &mut self,
        snow: &mut Snow,
        (before, from): (f32, [f32; 2]),
        layer: effects_core::ObjectLayer,
    ) {
        let (after, anchor) = self.coat();
        let dt = f64::from(snow.params.dt);
        let d = &self.drawing;
        if dt > 0.
            && after < before
            && let Some((_, mask)) = d.preview_frame()
        {
            let mut origin = anchor;
            origin[1] -= self.bed.cat_lift(&d.uniforms(), snow);
            let velocity =
                std::array::from_fn(|i| (f64::from(anchor[i] - from[i]) / dt).clamp(-320., 320.));
            let release = &d.release;
            let delay = if release.speed == 0. {
                dt * 0.5
            } else {
                (dt - release.age).max(0.)
            };
            let size = d.size.0;
            let loose = |at, speed, area| Loose {
                at,
                carried: velocity,
                speed,
                delay,
                area,
                size,
            };
            // Carry sub-grain losses between ticks so a walk at high refresh
            // sheds the same amount as a sequence of larger steps.
            let mut last = None;
            d.lost_snow(mask, origin, before, after, |at, area, crown| {
                let speed = release.speed * if crown { 1. } else { 0.52 };
                last = Some((at, speed));
                self.dusting.loose += area;
                let clump = self.dusting.serial % 10 == 8;
                let mass = if clump { 1.05 } else { 0.39 };
                if self.dusting.loose >= mass {
                    self.dusting.loose -= mass;
                    snow.shatter
                        .shed(loose(at, speed, mass), self.dusting.serial);
                    self.dusting.serial += 1;
                }
            });
            if after == 0. {
                let rest = std::mem::take(&mut self.dusting.loose);
                if rest >= 0.15
                    && let Some((at, speed)) = last
                {
                    snow.shatter
                        .shed(loose(at, speed, rest), self.dusting.serial);
                    self.dusting.serial += 1;
                }
            }
        }
        // Request the existing paw readback in time for the first reversal.
        let airborne = snow.shatter.follow_coat(&self.bed, layer);
        self.needs_bed |= airborne
            || after > 0. && (clearing(self.state, self.stage) || shed_ms(self.state).is_some());
    }
}

impl Drawing {
    fn lost_snow(
        &self,
        mask: &[u8],
        origin: [f32; 2],
        before: f32,
        after: f32,
        mut emit: impl FnMut([f64; 2], f64, bool),
    ) {
        let [hi, lo] = [before, after].map(front);
        let quad = &self.vertices[4..8];
        let [w, h] = FrameSet::SIZE;
        // Two joint-local strips bound the crown and spine, even when the
        // whole capture is mirrored or swinging around the grip.
        let [[hx, hy], [bx, by]] = self.release.centers.map(|p| p.map(|v| v.round() as i32));
        let head = (hx - 18..hx + 18, hy - 28..hy - 9);
        let back = (bx - 32..bx + 32, by - 32..by - 3);
        for (crown, (xs, ys)) in [(true, &head), (false, &back)] {
            for y in ys.start.max(0)..ys.end.min(h as i32) {
                for x in xs.start.max(0)..xs.end.min(w as i32) {
                    let i = (y as usize * w + x as usize) * 4;
                    let a = f32::from(mask[i + 3]);
                    if a == 0. {
                        continue;
                    }
                    if !crown && head.0.contains(&x) && head.1.contains(&y) {
                        continue;
                    }
                    let cover = |t: f32| ((t * a - f32::from(mask[i + 2])) / EDGE).clamp(0., a);
                    let lost = cover(hi) - cover(lo);
                    if lost <= 0. {
                        continue;
                    }
                    let at = std::array::from_fn(|j| {
                        let p = quad[0].world[j];
                        f64::from(
                            origin[j]
                                + p
                                + (quad[1].world[j] - p) * (x as f32 + 0.5) / w as f32
                                + (quad[2].world[j] - p) * (y as f32 + 0.5) / h as f32,
                        )
                    });
                    emit(at, f64::from(lost) / (4. * 255.), crown);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
