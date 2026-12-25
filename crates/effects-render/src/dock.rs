//! The Dock grows and shrinks smoothly as its tiles come and go, but is read in steps. When it
//! slides off the bottom of the screen and back, only the outcome is read.
use super::*;
use effects_core::objects::{shelf, support_moved};

/// How far the snow trails the Dock's ends, in seconds.
const LAG: f64 = 0.045;
/// How long the system takes to slide the Dock out and back in, in seconds.
const SINK: f64 = 0.2;
const RISE: f64 = 0.21;
/// It starts back a moment late, as if it had to come from farther than just out of sight.
const FAR: f64 = 1.15;
/// How far beside the Dock the floor's pile starts to curve down, in points.
pub(super) const FLOOR_END: f32 = 30.;

/// `Params::floor_round` for the Dock where it is, so that the pile takes its shape as it comes up.
pub(super) fn floor_round(dock: Option<Rect>, floor: f32) -> f32 {
    shelf(dock, floor.into()).map_or(0., |d| ((floor - d.y as f32) / FLOOR_END).clamp(0., 1.))
}

impl Params {
    /// The share of its height that the floor's pile shows at `x`, as `floor_end` in snow.wgsl.
    pub(crate) fn floor_share(&self, x: f32) -> f32 {
        let [left, _, width, _] = self.rect[0];
        let rest = 1. - ((left - x).max(x - left - width) / FLOOR_END).clamp(0., 1.);
        1. - self.floor_round * (1. - (1. - rest * rest).sqrt())
    }
}

#[derive(Default)]
pub(super) struct Slide {
    /// The bottom Dock in its place.
    up: Option<Rect>,
    /// How far it is out of the screen: 0 in its place, 1 just out of sight, and up to `FAR`.
    out: f64,
}

impl Slide {
    fn at(&self, dock: Rect, floor: f64) -> Rect {
        let t = self.out.min(1.);
        let y = dock.y + (floor - dock.y) * t * t * (3. - 2. * t);
        Rect { y, ..dock }
    }

    /// The Dock on its way out. Nothing stands on it any more, but its pile goes with it.
    pub(super) fn sinking(&self, floor: f64) -> Option<Rect> {
        self.up
            .filter(|_| self.out > 0. && self.out < 1.)
            .map(|dock| self.at(dock, floor))
    }
}

impl Snow {
    /// Where the Dock is this frame, on its way to where it was last read. Once it starts to
    /// leave, nothing stands on it; coming back, it lifts what is in its way. One that changes
    /// sides is there at once.
    pub fn dock_towards(&mut self, read: Option<Rect>) -> Option<Rect> {
        let floor = f64::from(self.params.screen[1]);
        let dt = f64::from(self.params.dt);
        let slide = &mut self.slide;
        let up = shelf(read, floor);
        if read.is_none() {
            slide.out = (slide.out + dt / SINK).min(FAR);
            return None;
        }
        slide.up = up;
        slide.out = if up.is_some() {
            (slide.out - dt / RISE).max(0.)
        } else {
            0.
        };
        if let Some(dock) = up.filter(|_| slide.out > 0.) {
            return Some(slide.at(dock, floor));
        }
        let (Some(from), Some(to)) = (self.dock, read) else {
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
                let next = snow.dock_towards(Some(read));
                snow.set_dock(next);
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
    fn a_dock_that_hides_takes_its_pile_down_and_comes_back_up_with_it() {
        const HELD: u32 = 1 << DOCK;
        let up = Rect::new(400., 916., 712., 66.);
        for hz in [30., 60., 120.] {
            let mut snow = Snow::new(1512., 982., DENSITIES[0].1, hz);
            let mut step = |read: Option<Rect>| {
                let dock = snow.dock_towards(read);
                snow.set_dock(dock);
                let p = snow.step(&[], &[]);
                (dock, p.surface[DOCK], p.hold_mask, p.clear_mask)
            };
            assert_eq!(step(Some(up)).0, Some(up), "there from the start");
            let (mut y, mut frames) = (916., 0.);
            loop {
                let (dock, pile, held, cleared) = step(None);
                assert_eq!((dock, cleared), (None, 0));
                frames += 1.;
                if held == HELD {
                    assert_eq!(pile.width, 0.);
                    break;
                }
                assert!(pile.width == 712. && pile.y > y && pile.y < 982.);
                y = pile.y;
            }
            assert!((frames / hz - 0.2).abs() < 0.04, "{hz}: {frames}");
            let (mut y, mut frames) = (982., 0.);
            while y > 916. {
                let (dock, pile, held, cleared) = step(Some(up));
                assert_eq!((pile.width, held, cleared), (712., 0, 0));
                assert_eq!(dock.unwrap().y as f32, pile.y);
                assert!(pile.y < y || y == 982.);
                (y, frames) = (pile.y, frames + 1.);
            }
            assert!((frames / hz - 0.24).abs() < 0.07, "{hz}: {frames}");
            // Turned back halfway, it goes on from there.
            step(None);
            let low = step(None).1.y;
            let turned = step(Some(up)).0.unwrap().y as f32;
            assert!((916. ..low).contains(&turned), "{hz}: {turned} {low}");
        }
    }

    #[test]
    fn the_floor_snow_rounds_off_as_the_dock_comes_up() {
        let mut snow = Snow::new(1512., 982., DENSITIES[0].1, 60.);
        let up = Rect::new(400., 916., 712., 66.);
        // The share that shows 40, 30, 6 and no points beside the Dock, on both sides.
        let mut shares = |read: Option<Rect>| {
            let dock = snow.dock_towards(read);
            snow.set_dock(dock);
            let p = snow.step(&[], &[]);
            [40., 30., 6., 0.].map(|d| {
                let [left, right] = [p.floor_share(400. - d), p.floor_share(1112. + d)];
                assert!((left - right).abs() < 1e-5);
                left
            })
        };
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(near(shares(Some(up)), [1., 1., 0.6, 0.]));
        let mut last = 0.;
        while last < 1. {
            let [far, _, _, edge] = shares(None);
            assert!(
                far == 1. && edge >= last && edge - last < 0.3,
                "{edge} {last}"
            );
            last = edge;
        }
        while last > 0. {
            let [far, _, _, edge] = shares(Some(up));
            assert!(
                far == 1. && edge <= last && last - edge < 0.4,
                "{edge} {last}"
            );
            last = edge;
        }
        // One at the side leaves the floor as it is.
        let side = Rect::new(0., 200., 75., 600.);
        assert_eq!(shares(Some(side)), [1.; 4]);
        assert_eq!(shares(None), [1.; 4]);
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
            Some(Rect::new(0., 200., 75., 600.)),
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
