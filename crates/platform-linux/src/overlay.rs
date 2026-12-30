//! Layer-shell surfaces on every output: one above app windows, and two right above the desktop
//! while the wallpaper moves. None of them takes the keyboard, and only the upper one the pointer,
//! on what the user can pick up; everything else goes to what is under it.

use std::io::ErrorKind;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::time::{Duration, Instant};

use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_buffer::WlBuffer, wl_callback, wl_callback::WlCallback,
    wl_compositor::WlCompositor, wl_output, wl_output::WlOutput, wl_region::WlRegion, wl_registry,
    wl_registry::WlRegistry, wl_seat::WlSeat, wl_shm::WlShm, wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{
    Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
};
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1;
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_v1::WpAlphaModifierV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_v1::WpColorManagementSurfaceV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use crate::gnome;
use crate::scene::{Painter, Target};
use crate::vulkan::SHORT;
use effects_render::motion::canvas;

mod card;
mod chain;
mod colour;
mod cursor;
mod hand;
mod idle;
mod keys;
mod shm;

/// Scales come in this many parts to the point.
const WHOLE: u32 = 120;

/// How large a picture is on screen, and how finely it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub points: [u32; 2],
    pub pixels: [u32; 2],
}

/// What a surface is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// The snow, above app windows.
    Front,
    /// The light of the wallpaper, on all of the desktop.
    Back,
    /// The geese, on these rows of the desktop: the first one and how many, in points.
    Sky([u32; 2]),
}

const PLACES: usize = 3;

impl Place {
    fn index(self) -> usize {
        match self {
            Self::Front => 0,
            Self::Back => 1,
            Self::Sky(_) => 2,
        }
    }
}

/// A connected screen, covered or not.
pub struct Output {
    output: WlOutput,
    /// Its number in the registry, never used twice.
    pub id: u32,
    /// The connector, such as `DP-1`: what KWin's window script calls it too.
    pub name: String,
    pub description: String,
    pub make: String,
    pub model: String,
    /// What the user's things on this screen are kept under.
    pub key: String,
    /// What surfaces go by where they have to be told their size.
    extent: Extent,
    /// By `Place`.
    covers: [Option<Cover>; PLACES],
}

/// How large an output is, as the compositor tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Extent {
    /// In the compositor's own measure.
    logical: [u32; 2],
    /// In pixels, as the user sees it: a screen on its side is higher than wide.
    pixels: [u32; 2],
    turned: bool,
    /// Pixels to a point, rounded up.
    scale: u32,
}

impl Extent {
    /// In points. GNOME may measure in pixels, whatever the scale is.
    fn points(&self) -> Option<[u32; 2]> {
        let [width, height] = self.pixels;
        let seen = if self.turned {
            [height, width]
        } else {
            [width, height]
        };
        let scale = if self.logical == seen {
            self.scale.max(1)
        } else {
            1
        };
        Some(self.logical.map(|n| n / scale)).filter(|size| !size.contains(&0))
    }
}

/// How surfaces get over the windows.
enum Shell {
    Layers(ZwlrLayerShellV1),
    /// GNOME has no layers. There they are windows, which Mistle's extension keeps in their place.
    Windows(XdgWmBase, ZxdgOutputManagerV1),
}

/// What the compositor takes a surface for.
enum Role {
    Layer(ZwlrLayerSurfaceV1),
    Window(XdgSurface, XdgToplevel),
}

impl Role {
    fn destroy(&self) {
        match self {
            Self::Layer(layer) => layer.destroy(),
            Self::Window(surface, window) => {
                window.destroy();
                surface.destroy();
            }
        }
    }
}

/// By this the extension knows the windows.
const LAYER: &str = "app.getmistle.mistle.layer";

struct Cover {
    id: u32,
    place: Place,
    surface: WlSurface,
    role: Role,
    /// Lets a picture be finer than the surface is large.
    fine: Option<WpViewport>,
    /// Tells how much finer it should be.
    tells: Option<WpFractionalScaleV1>,
    /// Lets the compositor fade the pictures.
    veil: Option<WpAlphaModifierSurfaceV1>,
    /// Pixels to a point, in parts of `WHOLE`.
    scale: u32,
    /// In points, once the compositor has said.
    points: Option<[u32; 2]>,
    shown: Option<Size>,
    /// Shown, and the compositor has not asked for the next picture yet.
    waiting: bool,
    /// One of these brings the pictures.
    chain: Option<chain::Chain>,
    sheets: Option<shm::Sheets>,
    /// Where it takes the pointer.
    reach: hand::Reach,
    /// While it says what colours the pictures have.
    told: Option<WpColorManagementSurfaceV1>,
}

/// Where the next picture goes.
pub enum Page {
    /// Straight to the screen.
    Straight(Target),
    /// To memory, and from there to the compositor.
    Copied,
}

impl Cover {
    /// What goes with the next picture: how large and how strongly, from 0 to 1, it is shown, and
    /// to say when to draw another.
    fn ask(&mut self, size: Size, strength: f64, handle: &QueueHandle<State>) {
        if let Some(veil) = &self.veil {
            veil.set_multiplier((strength.clamp(0.0, 1.0) * f64::from(u32::MAX)) as u32);
        }
        if let Some(viewport) = &self.fine
            && self.shown.replace(size) != Some(size)
        {
            let [width, height] = size.points.map(|n| n as i32);
            viewport.set_destination(width, height);
        }
        self.surface.frame(handle, self.id);
        self.waiting = true;
    }

    fn size(&self) -> Option<Size> {
        let points = self.points?;
        let pixels = points.map(|n| (n * self.scale + WHOLE / 2) / WHOLE);
        let stretches = self.place == Place::Back && self.fine.is_some();
        Some(Size {
            points,
            pixels: if stretches { canvas(pixels) } else { pixels },
        })
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        // It draws on the surface.
        self.chain = None;
        if let Some(told) = &self.told {
            told.destroy();
        }
        if let Some(tells) = &self.tells {
            tells.destroy();
        }
        if let Some(viewport) = &self.fine {
            viewport.destroy();
        }
        if let Some(veil) = &self.veil {
            veil.destroy();
        }
        self.role.destroy();
        self.surface.destroy();
    }
}

impl Output {
    fn holds(&self, cover: u32) -> bool {
        self.covers.iter().flatten().any(|c| c.id == cover)
    }

    /// Has the windows that lie on it as layers fill it.
    fn fit(&mut self) {
        let points = self.extent.points();
        for cover in self.covers.iter_mut().flatten() {
            let Role::Window(_, window) = &cover.role else {
                continue;
            };
            let size = points.map(|[width, height]| match cover.place {
                Place::Sky([_, rows]) => [width, rows],
                _ => [width, height],
            });
            if let Some([width, height]) = size.map(|s| s.map(|n| n as i32)) {
                window.set_min_size(width, height);
                window.set_max_size(width, height);
            }
            cover.points = size;
            if cover.fine.is_some() && cover.tells.is_none() {
                cover.scale = WHOLE * self.extent.scale.max(1);
            }
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.covers = Default::default();
        if self.output.version() >= 3 {
            self.output.release();
        }
    }
}

struct State {
    compositor: WlCompositor,
    shm: WlShm,
    shell: Shell,
    fine: Option<WpViewporter>,
    scales: Option<WpFractionalScaleManagerV1>,
    veils: Option<WpAlphaModifierV1>,
    colours: Option<colour::Colours>,
    outputs: Vec<Output>,
    hand: Option<hand::Hand>,
    idle: Option<idle::Idle>,
    keys: keys::Keys,
    /// Taken away once the events at hand are through, since that calls into the driver.
    gone: Vec<Output>,
    covers: u32,
    /// The device number of the one the compositor draws with.
    card: Option<u64>,
}

impl State {
    fn bind(&mut self, registry: &WlRegistry, handle: &QueueHandle<Self>, id: u32, version: u32) {
        let output = registry.bind(id, version.min(4), handle, ());
        if let Shell::Windows(_, outputs) = &self.shell {
            outputs.get_xdg_output(&output, handle, id);
        }
        self.outputs.push(Output {
            output,
            id,
            name: String::new(),
            description: String::new(),
            make: String::new(),
            model: String::new(),
            key: String::new(),
            extent: Extent::default(),
            covers: Default::default(),
        });
    }

    fn cover(&mut self, id: u32) -> Option<&mut Cover> {
        self.outputs
            .iter_mut()
            .flat_map(|o| o.covers.iter_mut().flatten())
            .find(|c| c.id == id)
    }
}

pub struct Overlay {
    state: State,
    queue: EventQueue<State>,
    connection: Connection,
    /// The GPU can't bring its pictures to the screen itself.
    copying: bool,
    /// When to see whether it can by now, where only the memory for that was missing.
    again: Option<Instant>,
    pause: Duration,
}

/// Until that is first tried, and at most. A try takes the snow away for a moment.
const PAUSE: Duration = Duration::from_secs(60);
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// How the error starts that says so.
pub const LOST: &str = "lost the compositor";
/// How the error starts that says the compositor ended the connection over something it was sent.
/// That may be a picture from a GPU it can't read from.
pub const REFUSED: &str = "the compositor refused";

fn lost(e: WaylandError) -> String {
    match e {
        WaylandError::Protocol(e) => format!("{REFUSED}: {e}"),
        e => format!("{LOST}: {e}"),
    }
}

/// The same for what handling events or a round trip came to.
fn undone(e: DispatchError) -> String {
    match e {
        DispatchError::Backend(e) => lost(e),
        e => format!("{LOST}: {e}"),
    }
}

/// Whether it went through; false when the socket is full or empty for now, which is no loss.
fn passed<T>(result: Result<T, WaylandError>) -> Result<bool, String> {
    match result {
        Ok(_) => Ok(true),
        Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => Ok(false),
        Err(e) => Err(lost(e)),
    }
}

impl Overlay {
    /// Connects and learns the outputs; nothing is shown yet.
    pub fn connect() -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|e| format!("Wayland: {e}"))?;
        let (globals, queue) = registry_queue_init::<State>(&connection)
            .map_err(|e| format!("Wayland registry: {e}"))?;
        let handle = queue.handle();
        let seat: Option<WlSeat> = globals.bind(&handle, 1..=5, ()).ok();
        let compositor: WlCompositor = globals
            .bind(&handle, 4..=6, ())
            .map_err(|e| format!("wl_compositor: {e}"))?;
        let shm: WlShm = globals
            .bind(&handle, 1..=1, ())
            .map_err(|e| format!("wl_shm: {e}"))?;
        let pictures = || {
            let surface = compositor.create_surface(&handle, ());
            cursor::Pictures::new(connection.clone(), shm.clone(), surface)
        };
        let hand = seat.clone();
        let hand =
            hand.map(|s| hand::Hand::new(s, globals.bind(&handle, 1..=1, ()).ok(), pictures));
        let mut state = State {
            compositor,
            shm,
            shell: match globals.bind(&handle, 1..=4, ()) {
                Ok(layers) => Shell::Layers(layers),
                // Without the extension they would be windows like any other.
                Err(_) if gnome::here() => globals
                    .bind(&handle, 1..=1, ())
                    .and_then(|base| Ok(Shell::Windows(base, globals.bind(&handle, 1..=3, ())?)))
                    .map_err(|e| format!("GNOME can't show Mistle: {e}"))?,
                Err(e) => return Err(format!("this desktop can't show Mistle: {e}")),
            },
            fine: globals.bind(&handle, 1..=1, ()).ok(),
            scales: globals.bind(&handle, 1..=1, ()).ok(),
            veils: globals.bind(&handle, 1..=1, ()).ok(),
            colours: globals
                .bind(&handle, 1..=1, ())
                .ok()
                .map(colour::Colours::new),
            outputs: Vec::new(),
            idle: globals
                .bind(&handle, 1..=1, ())
                .ok()
                .zip(seat)
                .map(|(notifier, seat)| idle::Idle::new(notifier, seat)),
            hand,
            keys: keys::Keys::default(),
            gone: Vec::new(),
            covers: 0,
            card: None,
        };
        card::ask(&globals, &handle);
        for global in globals.contents().clone_list() {
            if global.interface == "wl_output" {
                state.bind(globals.registry(), &handle, global.name, global.version);
            }
        }
        let mut overlay = Self {
            state,
            queue,
            connection,
            copying: false,
            again: None,
            pause: PAUSE,
        };
        overlay
            .queue
            .roundtrip(&mut overlay.state)
            .map_err(undone)?;
        let handle = overlay.queue.handle();
        let colours = overlay.state.colours.as_mut();
        if colours.is_some_and(|c| c.describe(&handle)) {
            overlay
                .queue
                .roundtrip(&mut overlay.state)
                .map_err(undone)?;
        }
        Ok(overlay)
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// The device number of the card the compositor draws with, if it tells.
    pub fn card(&self) -> Option<u64> {
        self.state.card
    }

    /// Whether pictures can be shown at less than their full strength.
    pub fn fades(&self) -> bool {
        self.state.veils.is_some()
    }

    pub fn outputs(&self) -> &[Output] {
        &self.state.outputs
    }

    /// Keys for `outputs`, in their order.
    pub fn set_keys(&mut self, keys: Vec<String>) {
        for (output, key) in self.state.outputs.iter_mut().zip(keys) {
            output.key = key;
        }
    }

    fn cover(&mut self, output: u32, place: Place) -> Option<&mut Cover> {
        let output = self.state.outputs.iter_mut().find(|o| o.id == output)?;
        output.covers[place.index()].as_mut()
    }

    /// Whether pictures go through memory, which is too much for more than the snow.
    pub fn copies(&self, painter: &Painter) -> bool {
        self.copying || painter.gpu.presenter.is_none()
    }

    /// Puts a surface at `place` on output `id`, or takes it away. A surface shows nothing before
    /// its first picture, and one that is gone costs the compositor nothing.
    pub fn show(&mut self, id: u32, place: Place, on: bool) {
        let handle = self.queue.handle();
        let state = &mut self.state;
        let Some(output) = state.outputs.iter_mut().find(|o| o.id == id) else {
            return;
        };
        let cover = &mut output.covers[place.index()];
        if on == cover.is_some() {
            return;
        }
        if !on {
            *cover = None;
            if let Some(hand) = state.hand.as_mut().filter(|_| place == Place::Front) {
                hand.surface_gone(id);
            }
            return;
        }
        state.covers += 1;
        let id = state.covers;
        let surface = state.compositor.create_surface(&handle, ());
        let role = match &state.shell {
            Shell::Layers(shell) => {
                let layer = shell.get_layer_surface(
                    &surface,
                    Some(&output.output),
                    match place {
                        Place::Front => Layer::Top,
                        Place::Back | Place::Sky(_) => Layer::Bottom,
                    },
                    // KWin takes this for the kind of window: anything but a panel would vanish
                    // when the desktop is shown and slide away when it changes.
                    "dock".into(),
                    &handle,
                    id,
                );
                let row = Anchor::Top | Anchor::Left | Anchor::Right;
                if let Place::Sky([top, height]) = place {
                    layer.set_anchor(row);
                    layer.set_size(0, height);
                    layer.set_margin(top as i32, 0, 0, 0);
                } else {
                    layer.set_anchor(row | Anchor::Bottom);
                }
                layer.set_exclusive_zone(-1);
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                Role::Layer(layer)
            }
            Shell::Windows(base, _) => {
                let shell = base.get_xdg_surface(&surface, &handle, id);
                let window = shell.get_toplevel(&handle, ());
                let (name, top) = match place {
                    Place::Front => ("front", 0),
                    Place::Back => ("back", 0),
                    Place::Sky([top, _]) => ("sky", top),
                };
                window.set_title(format!("{name} {top} {}", output.name));
                window.set_app_id(LAYER.into());
                // GNOME maximises a window this large if it can grow.
                if let Some([width, height]) = output.extent.points().map(|p| p.map(|n| n as i32)) {
                    let height = match place {
                        Place::Sky([_, rows]) => rows as i32,
                        _ => height,
                    };
                    window.set_min_size(width, height);
                    window.set_max_size(width, height);
                }
                Role::Window(shell, window)
            }
        };
        let nothing = state.compositor.create_region(&handle, ());
        surface.set_input_region(Some(&nothing));
        nothing.destroy();
        let fine = state.fine.as_ref();
        let fine = fine.map(|viewporter| viewporter.get_viewport(&surface, &handle, ()));
        let scales = state.scales.as_ref().filter(|_| fine.is_some());
        let tells = scales.map(|scales| scales.get_fractional_scale(&surface, &handle, id));
        // Without that word the output's own scale has to do.
        let scale = match (&fine, &tells) {
            (Some(_), None) => WHOLE * output.extent.scale.max(1),
            _ => WHOLE,
        };
        let veils = state.veils.as_ref();
        let veil = veils.map(|v| v.get_surface(&surface, &handle, ()));
        surface.commit();
        *cover = Some(Cover {
            id,
            place,
            surface,
            role,
            fine,
            tells,
            veil,
            scale,
            points: None,
            shown: None,
            waiting: false,
            chain: None,
            sheets: None,
            reach: hand::Reach::default(),
            told: None,
        });
    }

    /// The size to draw at, when `place` on output `id` wants a picture now.
    pub fn wants(&self, id: u32, place: Place) -> Option<Size> {
        let output = self.state.outputs.iter().find(|o| o.id == id)?;
        let cover = output.covers[place.index()].as_ref()?;
        let free = cover.sheets.as_ref().is_none_or(shm::Sheets::has_free);
        cover.size().filter(|_| !cover.waiting && free)
    }

    /// Where to draw the next picture for `place` on output `id`, of the `size` that `wants` gave;
    /// `None` when there is no room for one right now.
    pub fn page(&mut self, id: u32, place: Place, size: Size, painter: &Painter) -> Option<Page> {
        if self.copies(painter) {
            return Some(Page::Copied);
        }
        let handle = self.queue.handle();
        let colours = self.state.colours.as_ref().filter(|c| c.ready());
        let outputs = &mut self.state.outputs;
        let output = outputs.iter_mut().find(|o| o.id == id)?;
        let cover = output.covers[place.index()].as_mut()?;
        let page = match &mut cover.chain {
            Some(chain) => chain.take(size.pixels),
            none => chain::Chain::new(painter, &cover.surface, size.pixels, colours.is_some())
                .and_then(|chain| {
                    if chain.leaves_colours() {
                        cover.told = colours.and_then(|c| c.tell(&cover.surface, &handle));
                    }
                    none.insert(chain).take(size.pixels)
                }),
        };
        match page {
            Ok(target) => target.map(Page::Straight),
            Err(e) => {
                self.copy(&e);
                Some(Page::Copied)
            }
        }
    }

    /// Starts anew with pictures straight to the screen, once it is time to try that again.
    pub fn retry(&mut self) {
        if self.again.take_if(|at| *at <= Instant::now()).is_none() {
            return;
        }
        eprintln!("trying pictures straight to the screen again");
        self.copying = false;
        let outputs = self.state.outputs.iter();
        let covers = outputs.flat_map(|o| o.covers.iter().flatten().map(|c| (o.id, c.place)));
        for (id, place) in covers.collect::<Vec<_>>() {
            self.show(id, place, false);
        }
    }

    /// From now on pictures go through memory, which every compositor takes.
    fn copy(&mut self, why: &str) {
        eprintln!("copying every picture to the screen: {why}");
        self.copying = true;
        if why.starts_with(SHORT) {
            self.again = Some(Instant::now() + self.pause);
            self.pause = (self.pause * 2).min(LONGEST);
        }
        let outputs = self.state.outputs.iter_mut();
        for cover in outputs.flat_map(|o| o.covers.iter_mut().flatten()) {
            cover.chain = None;
            cover.waiting = false;
        }
    }

    /// Shows the page that `page` gave, drawn by now, at `strength` from 0 to 1. A copied one comes
    /// as `pixels`, premultiplied B, G, R, A.
    pub fn present(
        &mut self,
        id: u32,
        place: Place,
        size: Size,
        strength: f64,
        pixels: Option<&[u8]>,
    ) -> Result<(), String> {
        let handle = self.queue.handle();
        let shm = self.state.shm.clone();
        let outputs = &mut self.state.outputs;
        let cover = outputs.iter_mut().find(|o| o.id == id);
        let Some(cover) = cover.and_then(|o| o.covers[place.index()].as_mut()) else {
            return Ok(());
        };
        let Some(pixels) = pixels else {
            cover.ask(size, strength, &handle);
            match cover.chain.as_mut().map(chain::Chain::show) {
                // The driver has committed the surface.
                Some(Ok(true)) => {}
                Some(Err(e)) => self.copy(&e),
                _ => cover.waiting = false,
            }
            return Ok(());
        };
        let sheets = match &mut cover.sheets {
            Some(sheets) if sheets.size == size.pixels => sheets,
            stale => stale.insert(shm::Sheets::new(&shm, &handle, cover.id, size.pixels)?),
        };
        let Some(buffer) = sheets.fill(pixels) else {
            return Ok(());
        };
        if cover.told.is_none() {
            let colours = self.state.colours.as_ref();
            cover.told = colours.and_then(|c| c.tell(&cover.surface, &handle));
        }
        let [width, height] = size.pixels.map(|n| n as i32);
        cover.surface.attach(Some(buffer), 0, 0);
        cover.surface.damage_buffer(0, 0, width, height);
        cover.ask(size, strength, &handle);
        cover.surface.commit();
        Ok(())
    }

    /// Handles the events that have come; whether there were any.
    fn dispatch(&mut self) -> Result<bool, String> {
        let handled = self
            .queue
            .dispatch_pending(&mut self.state)
            .map_err(undone)?;
        self.state.gone.clear();
        Ok(handled > 0)
    }

    /// Sends what is queued, then handles events until something comes, `others` can be read or
    /// `timeout` is over.
    pub fn wait(
        &mut self,
        timeout: Option<Duration>,
        others: &[BorrowedFd<'_>],
    ) -> Result<(), String> {
        if self.dispatch()? {
            return Ok(());
        }
        let sent = passed(self.queue.flush())?;
        let Some(guard) = self.queue.prepare_read() else {
            return Ok(());
        };
        let mut fds: Vec<libc::pollfd> = std::iter::once(guard.connection_fd().as_raw_fd())
            .chain(others.iter().map(AsRawFd::as_raw_fd))
            .map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        if !sent {
            fds[0].events |= libc::POLLOUT;
        }
        let limit = timeout.map(|t| libc::timespec {
            tv_sec: t.as_secs() as libc::time_t,
            tv_nsec: libc::c_long::from(t.subsec_nanos() as i32),
        });
        let limit = limit.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
        // SAFETY: `fds` and `limit` outlive the call, and every descriptor in `fds` is open.
        let ready = unsafe {
            libc::ppoll(
                fds.as_mut_ptr(),
                fds.len() as libc::nfds_t,
                limit,
                std::ptr::null(),
            )
        };
        if ready > 0 && fds[0].revents & !libc::POLLOUT != 0 {
            passed(guard.read())?;
        } else {
            drop(guard);
        }
        self.dispatch()?;
        Ok(())
    }

    /// Takes every surface away and waits until the compositor has.
    pub fn close(&mut self) {
        self.listen(false);
        for output in &mut self.state.outputs {
            output.covers = Default::default();
        }
        let _ = self.queue.roundtrip(&mut self.state);
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, u32> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        &id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(cover) = state.cover(id) else {
            return;
        };
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer.ack_configure(serial);
                cover.points = Some([width, height]).filter(|s| !s.contains(&0));
            }
            // Its output is going, or the compositor doesn't want it. Either way it stays shut
            // until the output leaves or the screen is shown anew.
            zwlr_layer_surface_v1::Event::Closed => cover.points = None,
            _ => {}
        }
    }
}

impl Dispatch<XdgSurface, u32> for State {
    fn event(
        state: &mut Self,
        surface: &XdgSurface,
        event: xdg_surface::Event,
        &id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            if let Some(output) = state.outputs.iter_mut().find(|o| o.holds(id)) {
                output.fit();
            }
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        &id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.iter_mut().find(|o| o.id == id) else {
            return;
        };
        match event {
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                output.extent.logical = [width, height].map(|n| n.max(0) as u32);
            }
            zxdg_output_v1::Event::Name { name } if output.name.is_empty() => output.name = name,
            _ => {}
        }
    }
}

impl Dispatch<XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<WpFractionalScaleV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        &id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && let Some(cover) = state.cover(id)
        {
            cover.scale = scale.max(1);
        }
    }
}

impl Dispatch<WlCallback, u32> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        &id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some(cover) = state.cover(id)
        {
            cover.waiting = false;
        }
    }
}

impl Dispatch<WlBuffer, (u32, usize)> for State {
    fn event(
        state: &mut Self,
        buffer: &WlBuffer,
        event: wl_buffer::Event,
        &(id, sheet): &(u32, usize),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event
            && let Some(sheets) = state.cover(id).and_then(|c| c.sheets.as_mut())
        {
            sheets.release(buffer, sheet);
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
        let gnome = matches!(state.shell, Shell::Windows(..));
        let Some(known) = state.outputs.iter_mut().find(|o| &o.output == output) else {
            return;
        };
        match event {
            wl_output::Event::Name { name } => known.name = name,
            wl_output::Event::Description { description } => known.description = description,
            wl_output::Event::Geometry {
                make,
                model,
                transform,
                ..
            } => {
                (known.make, known.model) = (make, model);
                // Every other one is a quarter turn.
                let turn = transform.into_result().map_or(0, u32::from);
                known.extent.turned = turn % 2 == 1;
            }
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                ..
            } if flags.contains(wl_output::Mode::Current) => {
                known.extent.pixels = [width, height].map(|n| n.max(0) as u32);
            }
            wl_output::Event::Scale { factor } => known.extent.scale = factor.max(1) as u32,
            // All of the above has come.
            wl_output::Event::Done if gnome => known.fit(),
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_output" => state.bind(registry, handle, name, version),
            wl_registry::Event::GlobalRemove { name } => {
                let gone = state.outputs.extract_if(.., |o| o.id == name);
                state.gone.extend(gone);
                if let Some(hand) = &mut state.hand {
                    hand.surface_gone(name);
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore WlRegion);
delegate_noop!(State: ignore ZwlrLayerShellV1);
delegate_noop!(State: ignore XdgToplevel);
delegate_noop!(State: ignore ZxdgOutputManagerV1);
delegate_noop!(State: ignore WpAlphaModifierV1);
delegate_noop!(State: ignore WpAlphaModifierSurfaceV1);
delegate_noop!(State: ignore WpViewporter);
delegate_noop!(State: ignore WpViewport);
delegate_noop!(State: ignore WpFractionalScaleManagerV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_output_measured_in_pixels_has_fewer_points() {
        let extent = |logical, pixels, turned, scale| Extent {
            logical,
            pixels,
            turned,
            scale,
        };
        let points = |extent: Extent| extent.points();
        let large = [3200, 2000];
        assert_eq!(points(extent(large, large, false, 2)), Some([1600, 1000]));
        assert_eq!(
            points(extent([1600, 1000], large, false, 2)),
            Some([1600, 1000])
        );
        assert_eq!(points(extent(large, large, false, 1)), Some(large));
        // One and a half pixels to a point count as two.
        assert_eq!(
            points(extent([2133, 1333], large, false, 2)),
            Some([2133, 1333])
        );
        assert_eq!(
            points(extent([2000, 3200], large, true, 2)),
            Some([1000, 1600])
        );
        assert_eq!(points(Extent::default()), None);
    }
}
