//! The world as the cat measures it. Her rig, her schedule and every distance in here are made for
//! one size. Drawn twice as large, she has the same steps to take in a world half as large.
use super::*;
use effects_core::Window;
use std::borrow::Cow;

/// How many times as large as in her rig she is drawn.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Size(pub(super) f64);

impl Default for Size {
    fn default() -> Self {
        Self(1.)
    }
}

/// Everything but the `snow` itself is in her points.
#[derive(Clone, Copy)]
pub(super) struct World<'a> {
    pub(super) snow: &'a Snow,
    pub(super) size: f64,
    pub(super) screen: [f64; 2],
    pub(super) dock: Option<Rect>,
}

#[cfg(test)]
impl<'a> From<&'a Snow> for World<'a> {
    fn from(snow: &'a Snow) -> Self {
        Self::new(snow, 1.)
    }
}

impl<'a> World<'a> {
    pub(super) fn new(snow: &'a Snow, size: f64) -> Self {
        Self {
            snow,
            size,
            screen: snow.params().screen.map(|v| f64::from(v) / size),
            dock: snow.dock().map(|d| d.scaled(1. / size)),
        }
    }

    /// The Dock, if she has room on it.
    pub(super) fn ledge(&self) -> Option<Rect> {
        let height = f64::from(self.snow.params().screen[1]);
        let mut d = shelf(self.snow.dock(), height)?.scaled(1. / self.size);
        let right = (d.x + d.width).min(self.screen[0]);
        d.x = d.x.max(0.);
        d.width = right - d.x;
        (d.width >= 2. * REACH && (52. ..=self.screen[1]).contains(&d.y)).then_some(d)
    }

    pub(super) fn dock_span(&self) -> [f32; 2] {
        self.dock.map_or([0.; 2], |d| [d.x as f32, d.width as f32])
    }

    pub(super) fn pointer(&self) -> Option<[f64; 2]> {
        let (_, at) = self.snow.pointer?;
        Some(at.map(|v| v / self.size))
    }

    /// Whether she and the objects are in front of the windows.
    pub(super) fn in_front(&self) -> bool {
        self.snow.params().foreground_balls & (1 << 31) != 0
    }

    /// The `windows` have to be in her points already.
    pub(super) fn view<'w>(&self, view: View<'_>, windows: &'w [Window]) -> View<'w> {
        let by = 1. / self.size;
        View {
            windows,
            dock: view.dock.map(|r| r.scaled(by)),
            fade: view.fade.map(|r| r.scaled(by)),
        }
    }

    pub(super) fn windows<'w>(&self, windows: &'w [Window]) -> Cow<'w, [Window]> {
        if self.size == 1. {
            return windows.into();
        }
        let scaled = windows.iter().map(|w| Window {
            frame: w.frame.scaled(1. / self.size),
            ..*w
        });
        scaled.collect()
    }

    /// Whether snow lies on a window with this frame.
    pub(super) fn catches_snow(&self, frame: &Rect) -> bool {
        crate::catches_snow(&frame.scaled(self.size))
    }
}
