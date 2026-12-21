use super::*;
use effects_core::{DEFAULT_DENSITY, DENSITIES};

const SHED_MS: u64 = 4_000;
// Shed even a full coat during the 3D cradle roll before the first empty snow mask (~frame 85 / 2159 ms).
const HUG_SHED_MS: u64 = 2_000;

pub(super) struct Dusting {
    last_ms: u64,
    // Flake-milliseconds keep the accumulation clock independent of frame rate and power changes.
    pub(super) amount: u64,
    full: u64,
}

impl Dusting {
    pub(super) fn new(fill_ms: u64) -> Self {
        Self {
            last_ms: 0,
            amount: 0,
            full: fill_ms.max(1) * u64::from(DENSITIES[DEFAULT_DENSITY].1.flakes),
        }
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
        if let Some(shed_ms) = match self.state {
            State::Start | State::Walk | State::Stop => Some(SHED_MS),
            State::Hug if self.drawing.frames.is_some() => Some(HUG_SHED_MS),
            _ => None,
        } {
            let shed = (u128::from(dt) * u128::from(d.full)).div_ceil(u128::from(shed_ms));
            d.amount = d
                .amount
                .saturating_sub(u64::try_from(shed).unwrap_or(u64::MAX));
            return None;
        }
        let flakes = snow.params().count;
        if flakes == 0
            || d.amount == d.full
            || self.hidden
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
    fn sheltered(&self, view: View<'_>, bed: &Bed, snow: &Snow) -> bool {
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
            (f64::from(bed.cat_lift(u, snow)), 0.)
        } else {
            (0., if u.slot == 0 { 16. } else { 8.4 })
        };
        let [head, back] = self
            .snow_bounds
            .map(|r| Rect::new(x + r.x, y + r.y - lift - margin, r.width, r.height + margin));
        let covers = |r: Rect| r.intersects(&head) || r.intersects(&back);
        view.fade.is_some_and(covers) || view.windows.iter().any(|w| covers(w.frame))
    }
}

pub(super) fn clearing(state: State, stage: Stage) -> bool {
    state == State::Shake || stage == Stage::ClearSnow
}

pub(super) fn bounds(pose: &art::Pose) -> [Rect; 2] {
    [("snow", "head"), ("snow-back", "chest")].map(|(snow, body)| {
        let Some(part) = pose.part(snow).or_else(|| pose.part(body)) else {
            return Rect::default();
        };
        let [_, _, w, h] = art::TEXTURE_TILES[part.tile];
        let [c, s] = part.rotation;
        let [x, y] = part.origin;
        let width = c.abs() * w + s.abs() * h;
        let height = s.abs() * w + c.abs() * h;
        Rect::new(
            f64::from(x + (c * w - s * h - width) * 0.5),
            f64::from(y + (s * w + c * h - height) * 0.5),
            f64::from(width),
            f64::from(height),
        )
    })
}
