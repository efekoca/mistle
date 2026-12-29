//! The user's cursors as pictures, for compositors that know none by name, as GNOME before 45.

use wayland_client::Connection;
use wayland_client::protocol::wl_pointer::WlPointer;
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_cursor::CursorTheme;

use crate::gnome;

const SIZE: u32 = 24;

pub(super) struct Pictures {
    connection: Connection,
    shm: WlShm,
    surface: WlSurface,
    /// For a screen with this many pixels to a point.
    theme: Option<(CursorTheme, u32)>,
}

impl Pictures {
    pub(super) fn new(connection: Connection, shm: WlShm, surface: WlSurface) -> Self {
        Self {
            connection,
            shm,
            surface,
            theme: None,
        }
    }

    fn load(&self, scale: u32) -> Option<CursorTheme> {
        let shm = self.shm.clone();
        let theme = if gnome::here() {
            let ask = |key| gnome::gsettings(&["get", "org.gnome.desktop.interface", key]);
            let name = ask("cursor-theme").unwrap_or_default();
            let size = ask("cursor-size").ok().and_then(|size| size.parse().ok());
            let size = size.filter(|size| *size > 0).unwrap_or(SIZE);
            CursorTheme::load_from_name(
                &self.connection,
                shm,
                name.trim_matches('\''),
                size * scale,
            )
        } else {
            CursorTheme::load(&self.connection, shm, SIZE * scale)
        };
        theme.inspect_err(|e| eprintln!("no cursors: {e}")).ok()
    }

    /// Shows the first of `names` that the theme has.
    pub(super) fn show(&mut self, pointer: &WlPointer, entered: u32, names: &[&str], scale: u32) {
        if self
            .theme
            .as_ref()
            .is_none_or(|(_, for_scale)| *for_scale != scale)
        {
            self.theme = self.load(scale).map(|theme| (theme, scale));
        }
        let Some((theme, _)) = &mut self.theme else {
            return;
        };
        let known = names.iter().find(|name| theme.get_cursor(name).is_some());
        let Some(picture) = known.and_then(|name| theme.get_cursor(name)) else {
            return;
        };
        let picture = &picture[0];
        let [x, y] = <[u32; 2]>::from(picture.hotspot()).map(|n| (n / scale) as i32);
        let (width, height) = picture.dimensions();
        self.surface.set_buffer_scale(scale as i32);
        self.surface.attach(Some(picture), 0, 0);
        (self.surface).damage_buffer(0, 0, width as i32, height as i32);
        self.surface.commit();
        pointer.set_cursor(entered, Some(&self.surface), x, y);
    }
}
