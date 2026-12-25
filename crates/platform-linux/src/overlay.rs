//! One layer-shell surface per output, above app windows. It takes no pointer input and never
//! the keyboard, so every click and key goes to what is under it.

use std::os::fd::AsRawFd;
use std::time::Duration;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_output, wl_output::WlOutput,
    wl_region::WlRegion, wl_registry, wl_shm::WlShm, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

pub struct Screen {
    pub output: WlOutput,
    pub name: String,
    pub surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    /// The size the compositor gave the surface, in logical pixels; zero until it has.
    pub size: [u32; 2],
    pub closed: bool,
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.layer.destroy();
        self.surface.destroy();
    }
}

pub struct State {
    pub compositor: WlCompositor,
    pub shm: WlShm,
    layer_shell: ZwlrLayerShellV1,
    pub screens: Vec<Screen>,
}

pub struct Overlay {
    pub connection: Connection,
    queue: EventQueue<State>,
    pub handle: QueueHandle<State>,
    pub state: State,
}

impl Overlay {
    /// Covers every output; returns once each surface has its size.
    pub fn new() -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|e| format!("Wayland: {e}"))?;
        let (globals, queue) = registry_queue_init::<State>(&connection)
            .map_err(|e| format!("Wayland registry: {e}"))?;
        let handle = queue.handle();
        let compositor: WlCompositor = globals
            .bind(&handle, 4..=6, ())
            .map_err(|e| format!("wl_compositor: {e}"))?;
        let shm: WlShm = globals
            .bind(&handle, 1..=1, ())
            .map_err(|e| format!("wl_shm: {e}"))?;
        let layer_shell: ZwlrLayerShellV1 = globals
            .bind(&handle, 1..=4, ())
            .map_err(|e| format!("the compositor has no layer shell: {e}"))?;
        let outputs: Vec<WlOutput> = globals.contents().with_list(|list| {
            list.iter()
                .filter(|g| g.interface == "wl_output")
                .map(|g| {
                    globals
                        .registry()
                        .bind(g.name, g.version.min(4), &handle, ())
                })
                .collect()
        });
        let mut state = State {
            compositor,
            shm,
            layer_shell,
            screens: Vec::new(),
        };
        // Each output's name arrives while the surfaces wait for their sizes.
        for (i, output) in outputs.into_iter().enumerate() {
            let surface = state.compositor.create_surface(&handle, ());
            let layer = state.layer_shell.get_layer_surface(
                &surface,
                Some(&output),
                Layer::Top,
                "mistle".into(),
                &handle,
                i,
            );
            layer.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            let nothing = state.compositor.create_region(&handle, ());
            surface.set_input_region(Some(&nothing));
            nothing.destroy();
            surface.commit();
            state.screens.push(Screen {
                output,
                name: String::new(),
                surface,
                layer,
                size: [0, 0],
                closed: false,
            });
        }
        let mut overlay = Self {
            connection,
            queue,
            handle,
            state,
        };
        while overlay
            .state
            .screens
            .iter()
            .any(|s| s.size == [0, 0] && !s.closed)
        {
            overlay
                .queue
                .blocking_dispatch(&mut overlay.state)
                .map_err(|e| format!("Wayland: {e}"))?;
        }
        Ok(overlay)
    }

    /// Sends what is queued, then handles events for at most `wait`.
    pub fn pump(&mut self, wait: Duration) -> Result<(), String> {
        let lost = |e: &dyn std::fmt::Display| format!("Wayland: {e}");
        self.queue.flush().map_err(|e| lost(&e))?;
        if let Some(guard) = self.queue.prepare_read() {
            let mut fd = libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `fd` is one valid pollfd for the duration of the call.
            let ready = unsafe { libc::poll(&mut fd, 1, wait.as_millis() as i32) };
            if ready > 0 {
                guard.read().map_err(|e| lost(&e))?;
            }
        }
        self.queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| lost(&e))?;
        Ok(())
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, usize> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        &screen: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer.ack_configure(serial);
                state.screens[screen].size = [width, height];
            }
            zwlr_layer_surface_v1::Event::Closed => state.screens[screen].closed = true,
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        output: &WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event
            && let Some(screen) = state.screens.iter_mut().find(|s| &s.output == output)
        {
            screen.name = name;
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore WlRegion);
delegate_noop!(State: ignore ZwlrLayerShellV1);
