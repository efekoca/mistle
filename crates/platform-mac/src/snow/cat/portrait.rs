//! Keeps the picture of the cat up to date.
use super::{model::Drawer, *};
use effects_render::cat::model::Sitting;

#[derive(Default)]
pub(super) struct Portrait {
    drawer: Option<Drawer>,
    refusals: Refusals,
    sitting: Sitting,
}

impl Portrait {
    pub(super) fn draw(&mut self, commands: &Commands, cat: &mut Cat, scale: f32) {
        if cat.visible().is_none_or(|d| d.preview_frame().is_none()) {
            return;
        }
        if self.drawer.is_none() {
            let mesh = cat.visible().and_then(|drawing| drawing.mesh());
            self.drawer = self.refusals.ask(|| Drawer::new(&commands.device(), mesh?));
            if self.drawer.is_some() {
                cat.release_mesh();
            }
        }
        if let Some(drawer) = self.drawer.as_mut()
            && let Some((density, posed)) = self.sitting.pose(cat, scale)
            && drawer.draw(commands, density, posed).is_none()
        {
            self.sitting.refused();
        }
    }

    pub(super) fn pictures(&self) -> Option<(&Texture, Option<&Texture>)> {
        self.sitting
            .ready()
            .then(|| self.drawer.as_ref()?.pictures())?
    }

    pub(super) fn submitted(&mut self) {
        self.sitting.submitted();
    }
}
