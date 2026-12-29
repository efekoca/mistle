//! Pictures handed to the compositor through shared memory. This is the way to the screen for
//! now: it copies every frame through the CPU, where a GPU buffer would need no copy.

use std::io;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};

use wayland_client::QueueHandle;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_shm::{Format, WlShm};

use super::State;

/// One on screen, one the compositor may still be reading, one to fill.
const SHEETS: usize = 3;

pub struct Sheets {
    pub size: [u32; 2],
    map: *mut u8,
    /// Each with whether the compositor has it.
    sheets: Vec<(WlBuffer, bool)>,
}

fn failed(what: &str) -> String {
    format!("{what}: {}", io::Error::last_os_error())
}

impl Sheets {
    pub fn new(
        shm: &WlShm,
        handle: &QueueHandle<State>,
        cover: u32,
        size: [u32; 2],
    ) -> Result<Self, String> {
        let bytes = bytes(size);
        let whole = i32::try_from(SHEETS * bytes).map_err(|_| "the screen is too large")?;
        // SAFETY: plain calls on a fresh descriptor, which `OwnedFd` closes; the mapping covers
        // the whole file and stays until `drop`.
        let (fd, map) = unsafe {
            let raw = libc::memfd_create(c"mistle".as_ptr(), libc::MFD_CLOEXEC);
            if raw < 0 {
                return Err(failed("memfd_create"));
            }
            let fd = OwnedFd::from_raw_fd(raw);
            if libc::ftruncate(raw, libc::off_t::from(whole)) != 0 {
                return Err(failed("ftruncate"));
            }
            let map = libc::mmap(
                std::ptr::null_mut(),
                SHEETS * bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            );
            if map == libc::MAP_FAILED {
                return Err(failed("mmap"));
            }
            (fd, map.cast::<u8>())
        };
        let pool = shm.create_pool(fd.as_fd(), whole, handle, ());
        let [width, height] = size.map(|n| n as i32);
        let sheets = (0..SHEETS)
            .map(|i| {
                let start = (i * bytes) as i32;
                // Premultiplied B, G, R, A in memory.
                let format = Format::Argb8888;
                let data = (cover, i);
                let buffer =
                    pool.create_buffer(start, width, height, 4 * width, format, handle, data);
                (buffer, false)
            })
            .collect();
        pool.destroy();
        Ok(Self { size, map, sheets })
    }

    pub fn has_free(&self) -> bool {
        self.sheets.iter().any(|(_, held)| !held)
    }

    /// Copies `pixels` into a free sheet and counts it as the compositor's.
    pub fn fill(&mut self, pixels: &[u8]) -> Option<&WlBuffer> {
        let bytes = bytes(self.size);
        assert_eq!(pixels.len(), bytes, "a picture of another size");
        let i = self.sheets.iter().position(|(_, held)| !held)?;
        // SAFETY: sheet `i` lies inside the mapping, and the compositor has released it.
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.map.add(i * bytes), bytes) };
        let (buffer, held) = &mut self.sheets[i];
        *held = true;
        Some(buffer)
    }

    /// The compositor is done with `buffer`, which was sheet `i` of these or of ones they replaced.
    pub fn release(&mut self, buffer: &WlBuffer, i: usize) {
        if let Some((ours, held)) = self.sheets.get_mut(i)
            && ours == buffer
        {
            *held = false;
        }
    }
}

fn bytes([width, height]: [u32; 2]) -> usize {
    width as usize * height as usize * 4
}

impl Drop for Sheets {
    fn drop(&mut self) {
        for (buffer, _) in &self.sheets {
            buffer.destroy();
        }
        // SAFETY: the mapping was made in `new` with this length; the compositor keeps its own.
        unsafe { libc::munmap(self.map.cast(), SHEETS * bytes(self.size)) };
    }
}
