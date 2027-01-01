//! Keeps the picture of the cat up to date. She is drawn again only when her pose has changed.
use super::{model::Drawer, *};
use effects_render::cat::model::Posed;

/// The pose, and how many pixels there are in a point.
type Key = (usize, f32);

#[derive(Default)]
pub(super) struct Portrait {
    drawer: Option<Drawer>,
    refusals: Refusals,
    posed: Posed,
    shown: Option<Key>,
    /// The same, before the GPU has the commands.
    next: Option<Key>,
}

impl Portrait {
    pub(super) fn draw(&mut self, commands: &Commands, cat: &mut Cat, scale: f32) {
        let Some((pose, _)) = cat.visible().and_then(|drawing| drawing.preview_frame()) else {
            return;
        };
        if self.drawer.is_none() {
            let mesh = cat.visible().and_then(|drawing| drawing.mesh());
            self.drawer = self.refusals.ask(|| Drawer::new(&commands.device(), mesh?));
            if self.drawer.is_some() {
                cat.release_mesh();
            }
        }
        // The screen takes the mean of two by two pixels, so that her edges stay smooth as she moves.
        let key = (pose, 2. * scale);
        let Some(drawer) = self.drawer.as_mut().filter(|_| self.shown != Some(key)) else {
            return;
        };
        self.shown = None;
        self.next = cat
            .visible()
            .and_then(|drawing| drawing.pose(key.1, &mut self.posed))
            .and_then(|()| drawer.draw(commands, key.1, &self.posed))
            .map(|()| key);
    }

    pub(super) fn pictures(&self) -> Option<(&Texture, Option<&Texture>)> {
        self.shown.or(self.next)?;
        self.drawer.as_ref()?.pictures()
    }

    pub(super) fn submitted(&mut self) {
        self.shown = self.shown.or(self.next.take());
    }
}
