//! Carries the snow from one density to the next without flakes blinking in or out.

use effects_core::Density;

/// Seconds the flakes that come or go take to fade, all of them together.
const FADE: f32 = 1.2;

pub(crate) struct Flow {
    from: Density,
    /// The density being faded to and how far along that is, 0 to 1.
    to: Option<(Density, f32)>,
    wanted: Density,
}

/// What one frame draws of the change.
pub(crate) struct Fall {
    pub flakes: u32,
    /// The flakes from this one on are the ones that come or go, this much fainter.
    pub changing: u32,
    pub faint: f32,
    pub front_share: f32,
    pub front_alpha: f32,
}

impl Flow {
    pub fn new(density: Density) -> Self {
        Self {
            from: density,
            to: None,
            wanted: density,
        }
    }

    pub fn ease(&mut self, density: Density) {
        self.wanted = density;
    }

    /// Whether anything changed. A density asked for during a fade waits for it to end, unless it
    /// is the one being left: then the fade turns back.
    pub fn step(&mut self, dt: f32) -> bool {
        let (to, at) = match self.to {
            Some((to, at)) if self.wanted == self.from => {
                self.from = to;
                (self.wanted, 1.0 - at)
            }
            Some(change) => change,
            None if self.wanted != self.from => (self.wanted, 0.0),
            None => return false,
        };
        let at = at + dt / FADE;
        if at < 1.0 {
            self.to = Some((to, at));
        } else {
            self.from = to;
            self.to = None;
        }
        true
    }

    /// `flakes` gives the count a density gets on this screen.
    pub fn fall(&self, flakes: impl Fn(Density) -> u32) -> Fall {
        let from = flakes(self.from);
        let Some((to, at)) = self.to else {
            return Fall {
                flakes: from,
                changing: from,
                faint: 0.0,
                front_share: self.from.front_share,
                front_alpha: self.from.front_alpha,
            };
        };
        let at = at * at * (3.0 - 2.0 * at);
        let count = flakes(to);
        Fall {
            flakes: from.max(count),
            changing: from.min(count),
            faint: if count < from { at } else { 1.0 - at },
            front_share: to.front_share,
            front_alpha: self.from.front_alpha + (to.front_alpha - self.from.front_alpha) * at,
        }
    }
}
