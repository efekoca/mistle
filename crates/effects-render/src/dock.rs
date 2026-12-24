//! The Dock grows and shrinks smoothly as its tiles come and go, but is read in steps.
use super::*;
use effects_core::objects::support_moved;

/// How far the snow trails the Dock's ends, in seconds.
const LAG: f64 = 0.045;

impl Snow {
    /// Where the Dock is this frame, on its way to where it was last read. One that slides in or
    /// out or changes sides is there at once.
    pub fn dock_towards(&self, read: Option<Rect>) -> Option<Rect> {
        let (Some(from), Some(to)) = (self.dock(), read) else {
            return read;
        };
        let edges = |r: Rect| [r.x, r.y, r.x + r.width, r.y + r.height];
        let lies = |r: Rect| r.width > r.height;
        let (a, b) = (edges(from), edges(to));
        let apart = |i: usize| (b[i] - a[i]).abs();
        let across = usize::from(lies(to));
        let slides = [across, across + 2].map(|i| support_moved(true, apart(i)));
        if lies(from) != lies(to) || slides != [false; 2] || (0..4).all(|i| apart(i) < 0.25) {
            return read;
        }
        let share = 1. - (-f64::from(self.params().dt) / LAG).exp();
        let [x, y, right, bottom] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * share);
        Some(Rect::new(x, y, right - x, bottom - y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::DENSITIES;

    /// The Dock's left end as an app's tile grows in, in seconds and points, read on a Mac.
    const GROWS: [(f64, f64); 24] = [
        (0.0, 399.),
        (0.050, 397.),
        (0.073, 396.),
        (0.113, 395.),
        (0.128, 394.),
        (0.139, 393.),
        (0.167, 392.),
        (0.179, 390.),
        (0.195, 389.),
        (0.219, 387.),
        (0.229, 385.),
        (0.258, 384.),
        (0.273, 382.),
        (0.283, 380.),
        (0.297, 379.),
        (0.323, 378.),
        (0.334, 377.),
        (0.357, 376.),
        (0.368, 375.),
        (0.406, 374.),
        (0.450, 374.),
        (0.500, 374.),
        (0.550, 374.),
        (0.600, 374.),
    ];

    fn grown(t: f64) -> Rect {
        let x = GROWS.iter().rev().find(|r| r.0 <= t).unwrap().1;
        Rect::new(x, 916., 1512. - 2. * x, 66.)
    }

    #[test]
    fn a_growing_dock_is_followed_closely_and_its_pile_stays_put() {
        for hz in [30., 60., 120.] {
            let mut snow = Snow::new(1512., 982., DENSITIES[0].1, hz);
            snow.set_dock(Some(grown(0.)));
            snow.step(&[], &[]);
            let mut carried = 0.;
            for i in 1..(0.7 * hz) as u32 {
                let t = f64::from(i) / f64::from(hz);
                let before = snow.dock().unwrap();
                // The poller reads every 40 ms.
                let read = grown((t / 0.04).floor() * 0.04);
                snow.set_dock(snow.dock_towards(Some(read)));
                let dock = snow.dock().unwrap();
                let step = before.x - dock.x;
                assert!(
                    (0. ..=150. / f64::from(hz) + 1.).contains(&step),
                    "{hz} {t}: {step}"
                );
                assert!((dock.x - grown(t).x).abs() < 11., "{hz} {t}: {dock:?}");
                assert!((dock.x + dock.width / 2. - 756.).abs() < 1e-9);
                let surface = snow.step(&[], &[]).surface[DOCK];
                carried += surface.shift as f32 * surface.col_w;
                assert!((surface.x0 - carried - 399.).abs() <= 1.01, "{hz} {t}");
            }
            assert_eq!(snow.dock(), Some(grown(1.)));
        }
    }

    #[test]
    fn only_a_dock_that_keeps_its_place_glides() {
        let mut snow = Snow::new(1512., 982., DENSITIES[0].1, 60.);
        let bottom = Rect::new(400., 916., 712., 66.);
        for to in [
            Some(bottom),
            Some(Rect::new(400., 960., 712., 66.)),
            Some(Rect::new(0., 200., 75., 600.)),
            None,
            Some(bottom),
        ] {
            assert_eq!(snow.dock_towards(to), to);
            snow.set_dock(to);
        }
        snow.set_dock(Some(Rect::new(0., 200., 75., 600.)));
        let longer = snow.dock_towards(Some(Rect::new(0., 180., 75., 640.)));
        assert!((180. ..200.).contains(&longer.unwrap().y));
    }
}
