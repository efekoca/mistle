//! Tells the compositor that pictures are in Display P3. Untold, it takes them for sRGB and shows
//! them a little pale.

use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_v1::WpColorManagementSurfaceV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    self, Feature, Primaries, RenderIntent, TransferFunction, WpColorManagerV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_creator_params_v1::WpImageDescriptionCreatorParamsV1;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::{
    self, WpImageDescriptionV1,
};

use super::State;

pub(super) struct Colours {
    manager: WpColorManagerV1,
    parametric: bool,
    p3: bool,
    /// The curve compositors assume where nothing is said.
    gamma: bool,
    described: Option<WpImageDescriptionV1>,
    ready: bool,
}

impl Colours {
    pub(super) fn new(manager: WpColorManagerV1) -> Self {
        Self {
            manager,
            parametric: false,
            p3: false,
            gamma: false,
            described: None,
            ready: false,
        }
    }

    /// Asks for our colours once the manager has said what it knows; false when it lacks them.
    pub(super) fn describe(&mut self, handle: &QueueHandle<State>) -> bool {
        if !(self.parametric && self.p3 && self.gamma) {
            return false;
        }
        let params = self.manager.create_parametric_creator(handle, ());
        params.set_primaries_named(Primaries::DisplayP3);
        params.set_tf_named(TransferFunction::Gamma22);
        self.described = Some(params.create(handle, ()));
        true
    }

    /// Whether surfaces can be told apart from sRGB.
    pub(super) fn ready(&self) -> bool {
        self.ready
    }

    /// From its next picture on, `surface` shows Display P3. Nobody else may give it colours.
    pub(super) fn tell(
        &self,
        surface: &WlSurface,
        handle: &QueueHandle<State>,
    ) -> Option<WpColorManagementSurfaceV1> {
        let described = self.described.as_ref().filter(|_| self.ready)?;
        let told = self.manager.get_surface(surface, handle, ());
        told.set_image_description(described, RenderIntent::Perceptual);
        Some(told)
    }
}

impl Dispatch<WpColorManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &WpColorManagerV1,
        event: wp_color_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wp_color_manager_v1::Event;
        let Some(colours) = &mut state.colours else {
            return;
        };
        match event {
            Event::SupportedFeature {
                feature: WEnum::Value(Feature::Parametric),
            } => colours.parametric = true,
            Event::SupportedPrimariesNamed {
                primaries: WEnum::Value(Primaries::DisplayP3),
            } => colours.p3 = true,
            Event::SupportedTfNamed {
                tf: WEnum::Value(TransferFunction::Gamma22),
            } => colours.gamma = true,
            _ => {}
        }
    }
}

impl Dispatch<WpImageDescriptionV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &WpImageDescriptionV1,
        event: wp_image_description_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(colours) = &mut state.colours else {
            return;
        };
        colours.ready = matches!(event, wp_image_description_v1::Event::Ready { .. });
    }
}

delegate_noop!(State: ignore WpImageDescriptionCreatorParamsV1);
delegate_noop!(State: ignore WpColorManagementSurfaceV1);
