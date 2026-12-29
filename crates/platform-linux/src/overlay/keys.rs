//! Hears Esc while everything else is hidden: a clear surface over every desktop has the keyboard,
//! and gets it back with a click.

use wayland_client::protocol::wl_keyboard::{self, KeyState, WlKeyboard};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use super::{Overlay, Shell, State, shm};

/// Esc, as the kernel numbers it.
const ESC: u32 = 1;

#[derive(Default)]
pub(super) struct Keys {
    /// The seat, while it has a keyboard.
    pub(super) seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    sheets: Vec<Sheet>,
    escaped: bool,
}

struct Sheet {
    output: u32,
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    view: Option<WpViewport>,
    pixel: Option<shm::Sheets>,
    /// Has had the keyboard, and lies under everything but the desktop since.
    settled: bool,
}

impl Drop for Sheet {
    fn drop(&mut self) {
        if let Some(view) = &self.view {
            view.destroy();
        }
        self.layer.destroy();
        self.surface.destroy();
    }
}

impl Overlay {
    /// Whether there is a keyboard to hear Esc from.
    pub fn has_keyboard(&self) -> bool {
        self.state.keys.seat.is_some()
    }

    /// Listens on every output, or no longer.
    pub fn listen(&mut self, on: bool) {
        let handle = self.queue.handle();
        let state = &mut self.state;
        if !on || state.keys.seat.is_none() {
            state.keys.sheets.clear();
            state.keys.escaped = false;
            release(state.keys.keyboard.take());
            return;
        }
        if state.keys.keyboard.is_none() {
            let seat = state.keys.seat.as_ref();
            state.keys.keyboard = seat.map(|seat| seat.get_keyboard(&handle, ()));
        }
        // GNOME's extension hears it by itself.
        let Shell::Layers(shell) = &state.shell else {
            return;
        };
        let outputs = &state.outputs;
        let there = |sheet: &Sheet| outputs.iter().any(|o| o.id == sheet.output);
        state.keys.sheets.retain(there);
        for output in outputs {
            if state.keys.sheets.iter().any(|s| s.output == output.id) {
                continue;
            }
            let surface = state.compositor.create_surface(&handle, ());
            // KWin gives the keyboard to a new surface above the windows, but not to one below.
            let layer = shell.get_layer_surface(
                &surface,
                Some(&output.output),
                Layer::Top,
                "dock".into(),
                &handle,
                Listening(output.id),
            );
            layer.set_anchor(Anchor::all());
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(match layer.version() {
                4.. => KeyboardInteractivity::OnDemand,
                _ => KeyboardInteractivity::Exclusive,
            });
            let view = state.fine.as_ref();
            let view = view.map(|(viewporter, _)| viewporter.get_viewport(&surface, &handle, ()));
            surface.commit();
            state.keys.sheets.push(Sheet {
                output: output.id,
                surface,
                layer,
                view,
                pixel: None,
                settled: false,
            });
        }
    }

    /// Whether Esc was pressed since the last call.
    pub fn escaped(&mut self) -> bool {
        std::mem::take(&mut self.state.keys.escaped)
    }
}

fn release(keyboard: Option<WlKeyboard>) {
    if let Some(keyboard) = keyboard.filter(|k| k.version() >= 3) {
        keyboard.release();
    }
}

impl State {
    /// The seat has a keyboard now, or none.
    pub(super) fn keyboard(&mut self, seat: &WlSeat, there: bool) {
        self.keys.seat = there.then(|| seat.clone());
        if !there {
            release(self.keys.keyboard.take());
        }
    }
}

pub(super) struct Listening(u32);

impl Dispatch<ZwlrLayerSurfaceV1, Listening> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        &Listening(output): &Listening,
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        let zwlr_layer_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        else {
            return;
        };
        layer.ack_configure(serial);
        let shm = state.shm.clone();
        let mut sheets = state.keys.sheets.iter_mut();
        let Some(sheet) = sheets.find(|s| s.output == output) else {
            return;
        };
        if let Some(view) = sheet.view.as_ref().filter(|_| width > 0 && height > 0) {
            view.set_destination(width as i32, height as i32);
        }
        if sheet.pixel.is_none() {
            match shm::Sheets::new(&shm, handle, 0, [1, 1]) {
                Ok(mut pixel) => {
                    sheet.surface.attach(pixel.fill(&[0; 4]), 0, 0);
                    sheet.surface.damage_buffer(0, 0, 1, 1);
                    sheet.pixel = Some(pixel);
                }
                Err(e) => eprintln!("can't listen for Esc: {e}"),
            }
        }
        sheet.surface.commit();
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => {
                let mut sheets = state.keys.sheets.iter_mut();
                let sheet = sheets.find(|s| s.surface == surface && !s.settled);
                if let Some(sheet) = sheet {
                    sheet.settled = true;
                    sheet.layer.set_layer(Layer::Bottom);
                    sheet.surface.commit();
                }
            }
            wl_keyboard::Event::Key {
                key: ESC,
                state: WEnum::Value(KeyState::Pressed),
                ..
            } => state.keys.escaped = true,
            _ => {}
        }
    }
}
