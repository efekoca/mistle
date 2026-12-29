//! Hears which card the compositor draws with. It sends the device number unasked with what it
//! says about the pictures it takes.

use wayland_client::globals::GlobalList;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::{
    self, ZwpLinuxDmabufFeedbackV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;

use super::State;

/// Asks for it; compositors that don't know the question draw without a card.
pub(super) fn ask(globals: &GlobalList, handle: &QueueHandle<State>) {
    if let Ok(pictures) = globals.bind::<ZwpLinuxDmabufV1, _, _>(handle, 4..=5, ()) {
        pictures.get_default_feedback(handle, ());
        pictures.destroy();
    }
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for State {
    fn event(
        state: &mut Self,
        feedback: &ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_linux_dmabuf_feedback_v1::Event;
        match event {
            Event::MainDevice { device } => {
                state.card = device.try_into().map(u64::from_ne_bytes).ok();
            }
            Event::Done => feedback.destroy(),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore ZwpLinuxDmabufV1);
