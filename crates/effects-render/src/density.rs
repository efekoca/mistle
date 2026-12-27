//! How the snow gets heavier and lighter: from above. Flakes in the air finish their fall, and
//! fewer or more come after them.

/// Seconds a new density takes to arrive at the top of the screen.
const TURN: f32 = 8.0;
/// Seconds the flakes that a preview adds take to fade in.
const FADE: f32 = 1.2;
/// Points of radius per second that a flake loses once nothing will replace it. The near ones land
/// first. Far ones fall for over a minute, so they dwindle away instead of keeping a last few.
const MELT: f32 = 0.05;
/// The same around a preview, and the seconds that takes with the largest flake.
const PREVIEW_MELT: f32 = 3.0;
const PREVIEW_LAST: f32 = 1.4;
/// Seconds after which no such flake is left: the largest has a radius of 3.6 points.
const LAST: f32 = 80.0;

pub(crate) struct Flow {
    /// The flakes and the foreground's opacity asked for, and the seconds left until then.
    to: (u32, f32),
    left: f32,
    /// Flakes from this one on aren't replaced when they land.
    supply: f32,
    front_alpha: f32,
    /// Seconds left for the flakes that a preview made superfluous.
    clearing: f32,
    faint: f32,
    /// New flakes appear all over the sky instead of coming from above.
    anywhere: bool,
    /// The largest supply in this stretch of `LAST` seconds and in the one before: flakes up to
    /// there may still be in the air.
    peaks: [f32; 2],
    stretch: f32,
}

impl Flow {
    pub fn new(flakes: u32, front_alpha: f32) -> Self {
        Self {
            to: (flakes, front_alpha),
            left: 0.0,
            supply: flakes as f32,
            front_alpha,
            clearing: 0.0,
            faint: 0.0,
            anywhere: true,
            peaks: [flakes as f32; 2],
            stretch: 0.0,
        }
    }

    pub fn ease(&mut self, flakes: u32, front_alpha: f32, preview: bool) {
        // A preview shows at once what is still on its way, even of the density asked for already.
        let hurry = preview && !self.anywhere;
        if self.to == (flakes, front_alpha) && !hurry {
            return;
        }
        self.to = (flakes, front_alpha);
        self.anywhere = preview;
        self.left = if preview { 0.0 } else { TURN };
        if preview {
            self.clearing = PREVIEW_LAST;
        }
        if preview && (hurry || flakes as f32 > self.supply) && self.faint == 0.0 {
            self.faint = 1.0;
        }
    }

    /// Whether anything changed.
    pub fn step(&mut self, dt: f32) -> bool {
        let to = (self.to.0 as f32, self.to.1);
        if (self.supply, self.front_alpha) == to
            && self.peaks == [self.supply; 2]
            && (self.faint, self.clearing) == (0.0, 0.0)
        {
            return false;
        }
        if self.left > dt {
            let share = dt / self.left;
            self.supply += (to.0 - self.supply) * share;
            self.front_alpha += (to.1 - self.front_alpha) * share;
            self.left -= dt;
        } else {
            (self.supply, self.front_alpha) = to;
            self.left = 0.0;
        }
        self.faint = (self.faint - dt / FADE).max(0.0);
        self.clearing = (self.clearing - dt).max(0.0);
        self.stretch += dt;
        if self.stretch >= LAST {
            self.stretch = 0.0;
            self.peaks = [self.supply, self.peaks[0]];
        }
        self.peaks[0] = self.peaks[0].max(self.supply);
        true
    }

    /// The flakes to run and draw.
    pub fn count(&self) -> u32 {
        self.peaks[0].max(self.peaks[1]).ceil() as u32
    }

    pub fn supply(&self) -> f32 {
        self.supply
    }

    pub fn front_alpha(&self) -> f32 {
        self.front_alpha
    }

    /// `Params::supply`.
    pub fn uniform(&self) -> [f32; 4] {
        let melt = if self.clearing > 0.0 {
            PREVIEW_MELT
        } else {
            MELT
        };
        let anywhere = f32::from(u8::from(self.anywhere));
        [self.supply, melt, self.faint, anywhere]
    }
}
