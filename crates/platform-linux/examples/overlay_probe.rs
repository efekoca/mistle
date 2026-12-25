//! Covers every output with a test pattern for a while: white dots and a band at half alpha. With
//! a point, clicks there halfway through, to show the click reaches the window under the overlay.
//!
//! `overlay_probe <seconds> [<x> <y>]`

#[cfg(target_os = "linux")]
fn main() {
    use std::time::{Duration, Instant};

    use platform_linux::overlay::Overlay;

    let args: Vec<String> = std::env::args().collect();
    let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let click: Option<(f64, f64)> = args
        .get(2)
        .zip(args.get(3))
        .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
    let mut overlay = Overlay::new().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let mut buffers = Vec::new();
    for screen in &overlay.state.screens {
        let [w, h] = screen.size;
        println!("screen {:?}: {w}x{h}", screen.name);
        let buffer = shm::pattern(&overlay, [w, h]);
        screen.surface.attach(Some(&buffer), 0, 0);
        screen.surface.damage_buffer(0, 0, w as i32, h as i32);
        screen.surface.commit();
        buffers.push(buffer);
    }
    println!("showing");
    let start = Instant::now();
    let mut clicker = click.map(|_| fake::Clicker::new(&overlay.connection));
    while start.elapsed().as_secs_f64() < secs {
        overlay.pump(Duration::from_millis(50)).unwrap();
        if let (Some(at), Some(c)) = (click, clicker.as_mut())
            && start.elapsed().as_secs_f64() > secs / 2.0
        {
            c.click(at);
            println!("clicked at {at:?}");
            clicker = None;
        }
    }
    println!("done");
}

#[cfg(target_os = "linux")]
mod shm {
    use std::os::fd::{AsFd, FromRawFd, OwnedFd};

    use platform_linux::overlay::Overlay;
    use wayland_client::protocol::{wl_buffer::WlBuffer, wl_shm::Format};

    /// Premultiplied BGRA, which is what `Argb8888` is in memory.
    pub fn pattern(overlay: &Overlay, [w, h]: [u32; 2]) -> WlBuffer {
        let size = (w * h * 4) as usize;
        // SAFETY: plain libc calls on a fresh memfd; the mapping is `size` bytes and unmapped
        // before returning, the fd handed to the compositor.
        let fd = unsafe {
            let raw = libc::memfd_create(c"mistle-probe".as_ptr(), libc::MFD_CLOEXEC);
            assert!(raw >= 0, "memfd_create");
            assert_eq!(libc::ftruncate(raw, size as i64), 0, "ftruncate");
            let map = libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                raw,
                0,
            );
            assert_ne!(map, libc::MAP_FAILED, "mmap");
            let pixels = std::slice::from_raw_parts_mut(map.cast::<u8>(), size);
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    let dot = (x % 40).abs_diff(20) < 5 && (y % 40).abs_diff(20) < 5;
                    let band = y.abs_diff(h / 2) < 40;
                    let v = if dot {
                        255
                    } else if band {
                        128
                    } else {
                        0
                    };
                    pixels[i..i + 4].copy_from_slice(&[v, v, v, v]);
                }
            }
            libc::munmap(map, size);
            OwnedFd::from_raw_fd(raw)
        };
        let handle = &overlay.handle;
        let pool = overlay
            .state
            .shm
            .create_pool(fd.as_fd(), size as i32, handle, ());
        let buffer = pool.create_buffer(
            0,
            w as i32,
            h as i32,
            (w * 4) as i32,
            Format::Argb8888,
            handle,
            (),
        );
        pool.destroy();
        buffer
    }
}

#[cfg(target_os = "linux")]
mod fake {
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
    use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;

    /// KWin's fake input, which it grants only when started with permission checks off.
    pub struct Clicker {
        queue: EventQueue<State>,
        input: OrgKdeKwinFakeInput,
    }

    pub struct State;

    impl Clicker {
        pub fn new(connection: &Connection) -> Self {
            let (globals, queue) = registry_queue_init::<State>(connection).unwrap();
            let input: OrgKdeKwinFakeInput = globals
                .bind(&queue.handle(), 4..=6, ())
                .expect("org_kde_kwin_fake_input");
            input.authenticate("Mistle probe".into(), "click through the overlay".into());
            Self { queue, input }
        }

        pub fn click(&mut self, (x, y): (f64, f64)) {
            const BTN_LEFT: u32 = 0x110;
            self.input.pointer_motion_absolute(x, y);
            self.input.button(BTN_LEFT, 1);
            self.input.button(BTN_LEFT, 0);
            self.queue.roundtrip(&mut State).unwrap();
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for State {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    delegate_noop!(State: ignore OrgKdeKwinFakeInput);
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("overlay_probe runs on Linux.");
}
