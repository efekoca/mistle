//! Up against a snowball with both paws: three heaves, and down again.
use super::escape::smooth;
use super::*;
use crate::objects::play::{CLEAR, HEAVY};

/// When both paws are on the ball.
const TOUCH: f64 = 880.;
/// When each heave builds up and eases off, and how strong it is. The same as in desktop-shove.js.
const HEAVES: [([f64; 4], f64); 3] = [
    ([920., 1240., 1300., 1620.], 0.8),
    ([1680., 2020., 2100., 2420.], 0.9),
    ([2480., 2920., 3520., 3760.], 1.),
];
/// A gap the paws still bridge.
const GAP: f64 = 2.;
/// With no more room than this before her face she pushes from where she sits. She leans across a
/// wider gap.
const CLOSE: f64 = 4.;

/// How hard the paws push at `ms` of the clip, from 0 to 1.
pub fn strain(ms: f64) -> f64 {
    HEAVES
        .iter()
        .map(|&([rise, top, ease, end], force)| {
            force * smooth((ms - rise) / (top - rise)) * (1. - smooth((ms - ease) / (end - ease)))
        })
        .sum()
}

/// Where the last heave eases off through the pose at `ms`.
fn let_go(ms: f64) -> f64 {
    let ([.., ease, end], _) = HEAVES[2];
    if ms >= ease {
        return ms;
    }
    let left = ((2. * strain(ms) - 1.).asin() / 3.).sin();
    ease + (end - ease) * (0.5 - left)
}

impl Ball {
    /// How far before its centre the standing cat's face meets it.
    fn face(&self) -> f64 {
        let [x, y, r] = [13., 24.4, 12.];
        x + ((self.radius + r).powi(2) - (self.radius - y).powi(2)).sqrt()
    }
}

impl CatSchedule {
    /// The room between a ball too big to hold and her face as she stands.
    fn ball_room(&self) -> f64 {
        self.ball_ahead()
            .filter(|&(b, _)| !self.holds(b))
            .map_or(f64::INFINITY, |(b, dx)| dx - b.face())
    }

    /// How far she gets before the ball stops her. One she can hold never does.
    pub(super) fn before_ball(&self) -> f64 {
        // One paw has to reach a lighter one.
        let light = self.ball.is_some_and(|b| b.radius < HEAVY);
        (self.ball_room() - if light { 0. } else { CLEAR }).max(0.)
    }

    pub(super) fn up_close(&self) -> bool {
        self.ball_room() < CLOSE
    }

    /// Whether she can lean on a ball too big to hold from where she is.
    pub(super) fn at_ball(&self) -> bool {
        self.before_ball() <= GAP
    }

    /// Whether the ball lies there and one paw can't send it off.
    pub(super) fn can_shove(&self) -> bool {
        !self.reduced
            && self.at_ball()
            && !self.within_paw()
            && self.ball.is_some_and(|b| b.speed == 0.)
    }

    /// The ball gave way or is gone. False if her paws weren't on it yet.
    pub(super) fn ease_off(&mut self) -> bool {
        if self.clock.elapsed < TOUCH || self.clock.until(self.clock.duration) == 0 {
            return false;
        }
        self.clock.elapsed = let_go(self.clock.elapsed);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letting_go_keeps_the_pose() {
        for ms in (880..5400).map(f64::from) {
            let to = let_go(ms);
            assert!(
                to >= ms && (strain(to) - strain(ms)).abs() < 1e-9,
                "{ms} {to}"
            );
        }
    }
}
