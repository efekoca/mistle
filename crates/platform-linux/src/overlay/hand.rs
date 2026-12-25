//! The user's pointer where a surface takes it: on what lies on the desktop.

use effects_core::Rect;
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;

use super::{Overlay, Place, State};
use crate::desktop::Touch;

/// The left button, as the kernel numbers it.
const LEFT: u32 = 0x110;

pub(super) struct Hand {
    // Pointers come from it for as long as it lives.
    _seat: WlSeat,
    shapes: Option<WpCursorShapeManagerV1>,
    pointer: Option<(WlPointer, Option<WpCursorShapeDeviceV1>)>,
    /// The output whose surface the pointer is on, and where.
    over: Option<(u32, [f64; 2])>,
    down: bool,
    entered: u32,
    touches: Vec<(u32, Touch)>,
}

impl Hand {
    pub(super) fn new(seat: WlSeat, shapes: Option<WpCursorShapeManagerV1>) -> Self {
        Self {
            _seat: seat,
            shapes,
            pointer: None,
            over: None,
            down: false,
            entered: 0,
            touches: Vec::new(),
        }
    }

    fn show(&self, shape: Shape) {
        if let Some((_, Some(device))) = &self.pointer {
            device.set_shape(self.entered, shape);
        }
    }

    fn tell(&mut self, touch: impl FnOnce([f64; 2]) -> Touch) {
        if let Some((output, at)) = self.over {
            self.touches.push((output, touch(at)));
        }
    }

    /// The pointer or the surface under it is gone, and no more is heard of the button.
    fn lift(&mut self) {
        if std::mem::take(&mut self.down) {
            self.tell(Touch::Up);
        }
        self.over = None;
    }

    pub(super) fn surface_gone(&mut self, output: u32) {
        if self.over.is_some_and(|(o, _)| o == output) {
            self.lift();
        }
    }

    fn hear(&mut self, output: impl Fn(&WlSurface) -> Option<u32>, event: wl_pointer::Event) {
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                self.lift();
                self.entered = serial;
                self.over = output(&surface).map(|o| (o, [surface_x, surface_y]));
                self.show(match self.over {
                    Some(_) => Shape::Grab,
                    None => Shape::Default,
                });
            }
            wl_pointer::Event::Leave { .. } => self.lift(),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                if let Some((_, at)) = &mut self.over {
                    *at = [surface_x, surface_y];
                }
                if self.down {
                    self.tell(Touch::Drag);
                }
            }
            wl_pointer::Event::Button {
                button: LEFT,
                state: WEnum::Value(state),
                ..
            } => {
                let down = state == ButtonState::Pressed;
                if down != std::mem::replace(&mut self.down, down) {
                    self.show(if down { Shape::Grabbing } else { Shape::Grab });
                    self.tell(if down { Touch::Down } else { Touch::Up });
                }
            }
            _ => {}
        }
    }
}

impl Overlay {
    /// What the pointer did since the last call, by output.
    pub fn touches(&mut self) -> Vec<(u32, Touch)> {
        let hand = self.state.hand.as_mut();
        hand.map(|h| std::mem::take(&mut h.touches))
            .unwrap_or_default()
    }

    /// From its next picture on, output `id`'s surface takes the pointer inside `area` but not
    /// where one of `covers` is; everything else goes to what is under it.
    pub fn reach(&mut self, id: u32, area: Option<Rect>, covers: impl Iterator<Item = Rect>) {
        let reach: Vec<[i32; 4]> = area.map_or_else(Vec::new, |area| {
            let covers = covers.filter(|c| c.intersects(&area));
            std::iter::once(area).chain(covers).map(whole).collect()
        });
        let handle = self.queue.handle();
        let compositor = self.state.compositor.clone();
        let Some(cover) = self.cover(id, Place::Front).filter(|c| c.reach != reach) else {
            return;
        };
        let region = compositor.create_region(&handle, ());
        for (i, &[x, y, w, h]) in reach.iter().enumerate() {
            if i == 0 {
                region.add(x, y, w, h);
            } else {
                region.subtract(x, y, w, h);
            }
        }
        cover.surface.set_input_region(Some(&region));
        region.destroy();
        cover.reach = reach;
    }
}

/// The whole points that `r` touches.
fn whole(r: Rect) -> [i32; 4] {
    let [x, y] = [r.x, r.y].map(f64::floor);
    let [right, bottom] = [r.x + r.width, r.y + r.height].map(f64::ceil);
    [x, y, right - x, bottom - y].map(|n| n as i32)
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities { capabilities } = event else {
            return;
        };
        let has = |what| matches!(capabilities, WEnum::Value(c) if c.contains(what));
        state.keyboard(seat, has(Capability::Keyboard));
        let has = has(Capability::Pointer);
        let Some(hand) = &mut state.hand else {
            return;
        };
        if has && hand.pointer.is_none() {
            let pointer = seat.get_pointer(handle, ());
            let device = hand.shapes.as_ref();
            let device = device.map(|s| s.get_pointer(&pointer, handle, ()));
            hand.pointer = Some((pointer, device));
        } else if !has && let Some((pointer, device)) = hand.pointer.take() {
            hand.lift();
            if let Some(device) = device {
                device.destroy();
            }
            if pointer.version() >= 3 {
                pointer.release();
            }
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let outputs = &state.outputs;
        let output = |surface: &WlSurface| {
            let covers =
                |o: &&super::Output| o.covers.iter().flatten().any(|c| c.surface == *surface);
            outputs.iter().find(covers).map(|o| o.id)
        };
        if let Some(hand) = &mut state.hand {
            hand.hear(output, event);
        }
    }
}

delegate_noop!(State: ignore WpCursorShapeManagerV1);
delegate_noop!(State: ignore WpCursorShapeDeviceV1);
