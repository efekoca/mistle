//! The user's pointer or finger where a surface takes it: on what lies on the desktop.

use std::time::Duration;

use effects_core::Rect;
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_touch::{self, WlTouch};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;

use super::cursor::Pictures;
use super::{Overlay, Place, State};
use crate::desktop::Touch;

/// The left button, as the kernel numbers it.
const LEFT: u32 = 0x110;

/// An output and how many pixels it has to a point.
type Under = (u32, u32);

pub(super) struct Hand {
    // Pointers come from it for as long as it lives.
    _seat: WlSeat,
    shapes: Option<WpCursorShapeManagerV1>,
    /// In their place.
    pictures: Option<Pictures>,
    pointer: Option<(WlPointer, Option<WpCursorShapeDeviceV1>)>,
    /// The output whose surface the pointer is on, and where.
    over: Option<(u32, [f64; 2])>,
    /// How many pixels that output has to a point.
    scale: u32,
    down: bool,
    entered: u32,
    screen: Option<WlTouch>,
    /// The one finger that counts, by its number, with the output it came down on and where it is.
    finger: Option<(i32, u32, [f64; 2])>,
    /// By output, with the compositor's time of each.
    touches: Vec<(u32, Touch, u32)>,
    /// Milliseconds, from any beginning; they wrap around.
    time: u32,
}

impl Hand {
    /// Without `shapes` the cursors come from `pictures`.
    pub(super) fn new(
        seat: WlSeat,
        shapes: Option<WpCursorShapeManagerV1>,
        pictures: impl FnOnce() -> Pictures,
    ) -> Self {
        Self {
            _seat: seat,
            pictures: shapes.is_none().then(pictures),
            shapes,
            pointer: None,
            over: None,
            scale: 1,
            down: false,
            entered: 0,
            screen: None,
            finger: None,
            touches: Vec::new(),
            time: 0,
        }
    }

    fn show(&mut self, shape: Shape) {
        match (&self.pointer, &mut self.pictures) {
            (Some((_, Some(device))), _) => device.set_shape(self.entered, shape),
            (Some((pointer, None)), Some(pictures)) => {
                let names = match shape {
                    Shape::Grab => ["grab", "openhand", "hand1"],
                    Shape::Grabbing => ["grabbing", "closedhand", "fleur"],
                    _ => ["default", "left_ptr", "arrow"],
                };
                pictures.show(pointer, self.entered, &names, self.scale);
            }
            _ => {}
        }
    }

    fn note(&mut self, output: u32, touch: Touch) {
        self.touches.push((output, touch, self.time));
    }

    fn tell(&mut self, touch: impl FnOnce([f64; 2]) -> Touch) {
        if let Some((output, at)) = self.over {
            self.note(output, touch(at));
        }
    }

    /// The pointer or the surface under it is gone, and no more is heard of the button.
    fn lift(&mut self) {
        if std::mem::take(&mut self.down) {
            self.tell(|_| Touch::Lost);
        }
        self.over = None;
    }

    pub(super) fn surface_gone(&mut self, output: u32) {
        if self.over.is_some_and(|(o, _)| o == output) {
            self.lift();
        }
        if self.finger.is_some_and(|(_, o, _)| o == output) {
            self.lose_finger();
        }
    }

    fn lose_finger(&mut self) {
        if let Some((_, output, _)) = self.finger.take() {
            self.note(output, Touch::Lost);
        }
    }

    fn feel(&mut self, output: impl Fn(&WlSurface) -> Option<Under>, event: wl_touch::Event) {
        match event {
            wl_touch::Event::Down {
                surface,
                id,
                x,
                y,
                time,
                ..
            } if !self.down && self.finger.is_none() => {
                if let Some((output, _)) = output(&surface) {
                    self.time = time;
                    self.finger = Some((id, output, [x, y]));
                    self.note(output, Touch::Down([x, y]));
                }
            }
            wl_touch::Event::Motion { id, x, y, time } => {
                if let Some((_, output, at)) = self.finger.as_mut().filter(|f| f.0 == id) {
                    *at = [x, y];
                    let output = *output;
                    self.time = time;
                    self.note(output, Touch::Drag([x, y]));
                }
            }
            wl_touch::Event::Up { id, time, .. } => {
                if let Some((_, output, at)) = self.finger.take_if(|f| f.0 == id) {
                    self.time = time;
                    self.note(output, Touch::Up(at));
                }
            }
            // The compositor makes something else of it.
            wl_touch::Event::Cancel => self.lose_finger(),
            _ => {}
        }
    }

    fn hear(&mut self, output: impl Fn(&WlSurface) -> Option<Under>, event: wl_pointer::Event) {
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                self.lift();
                self.entered = serial;
                let under = output(&surface);
                self.scale = under.map_or(1, |(_, scale)| scale);
                self.over = under.map(|(o, _)| (o, [surface_x, surface_y]));
                self.show(match self.over {
                    Some(_) => Shape::Grab,
                    None => Shape::Default,
                });
            }
            wl_pointer::Event::Leave { .. } => self.lift(),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                time,
            } => {
                self.time = time;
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
                time,
                ..
            } => {
                self.time = time;
                let down = state == ButtonState::Pressed && self.finger.is_none();
                if down != std::mem::replace(&mut self.down, down) {
                    if self.over.is_some() {
                        self.show(if down { Shape::Grabbing } else { Shape::Grab });
                    }
                    self.tell(if down { Touch::Down } else { Touch::Up });
                }
            }
            _ => {}
        }
    }
}

impl Overlay {
    /// What the hand did since the last call, by output, and how long before the last of it.
    pub fn touches(&mut self) -> Vec<(u32, Touch, Duration)> {
        let Some(hand) = &mut self.state.hand else {
            return Vec::new();
        };
        let last = hand.time;
        let ago = |time: u32| Duration::from_millis(last.wrapping_sub(time).into());
        let touches = std::mem::take(&mut hand.touches).into_iter();
        touches
            .map(|(o, touch, time)| (o, touch, ago(time)))
            .collect()
    }

    /// From its next picture on, output `id`'s surface takes the pointer and fingers inside `areas`
    /// but not where one of `covers` is; everything else goes to what is under it. Whether that is
    /// new.
    pub fn reach(&mut self, id: u32, areas: &[Rect], covers: impl Iterator<Item = Rect>) -> bool {
        let covers = covers.filter(|c| areas.iter().any(|a| c.intersects(a)));
        let reach = Reach {
            inside: areas.iter().copied().map(whole).collect(),
            outside: covers.map(whole).collect(),
        };
        let handle = self.queue.handle();
        let compositor = self.state.compositor.clone();
        let Some(cover) = self.cover(id, Place::Front).filter(|c| c.reach != reach) else {
            return false;
        };
        let region = compositor.create_region(&handle, ());
        for &[x, y, w, h] in &reach.inside {
            region.add(x, y, w, h);
        }
        for &[x, y, w, h] in &reach.outside {
            region.subtract(x, y, w, h);
        }
        cover.surface.set_input_region(Some(&region));
        region.destroy();
        cover.reach = reach;
        true
    }
}

/// The rectangles in which a surface takes the pointer, and those cut out of them.
#[derive(Default, PartialEq)]
pub(super) struct Reach {
    inside: Vec<[i32; 4]>,
    outside: Vec<[i32; 4]>,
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
        let fingers = has(Capability::Touch);
        let has = has(Capability::Pointer);
        let Some(hand) = &mut state.hand else {
            return;
        };
        if fingers && hand.screen.is_none() {
            hand.screen = Some(seat.get_touch(handle, ()));
        } else if !fingers && let Some(screen) = hand.screen.take() {
            hand.lose_finger();
            if screen.version() >= 3 {
                screen.release();
            }
        }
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

impl State {
    /// The output that `surface` lies on, when it is one of ours.
    fn output_of(outputs: &[super::Output], surface: &WlSurface) -> Option<Under> {
        let covers = |o: &&super::Output| o.covers.iter().flatten().any(|c| c.surface == *surface);
        let output = outputs.iter().find(covers)?;
        Some((output.id, output.extent.scale.max(1)))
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
        if let Some(hand) = &mut state.hand {
            hand.hear(|surface| Self::output_of(&state.outputs, surface), event);
        }
    }
}

impl Dispatch<WlTouch, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(hand) = &mut state.hand {
            hand.feel(|surface| Self::output_of(&state.outputs, surface), event);
        }
    }
}

delegate_noop!(State: ignore WpCursorShapeManagerV1);
delegate_noop!(State: ignore WpCursorShapeDeviceV1);
