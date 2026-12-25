//! Covers every output with a test pattern for a while: white dots and a band at half alpha.
//! Halfway through it can click, or drag from one point to another, through the overlay.
//!
//! `overlay_probe <seconds> [click <x> <y> | drag <x0> <y0> <x1> <y1>]`

#[cfg(target_os = "linux")]
fn main() {
    use std::time::{Duration, Instant};

    use platform_linux::overlay::Overlay;

    let args: Vec<String> = std::env::args().collect();
    let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let points: Vec<f64> = args.iter().skip(3).filter_map(|a| a.parse().ok()).collect();
    let gesture = match (args.get(2).map(String::as_str), points.as_slice()) {
        (Some("click"), &[x, y]) => Some(fake::Gesture::Click((x, y))),
        (Some("drag"), &[x0, y0, x1, y1]) => Some(fake::Gesture::Drag((x0, y0), (x1, y1))),
        (None, _) => None,
        _ => {
            eprintln!("usage: overlay_probe <seconds> [click <x> <y> | drag <x0> <y0> <x1> <y1>]");
            std::process::exit(2);
        }
    };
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
    let mut pending = gesture.map(|g| (g, fake::Clicker::new(&overlay.connection)));
    while start.elapsed().as_secs_f64() < secs {
        overlay.pump(Duration::from_millis(50)).unwrap();
        if start.elapsed().as_secs_f64() > secs / 2.0
            && let Some((gesture, mut clicker)) = pending.take()
        {
            clicker.perform(gesture);
            println!("{gesture:?} done at {:.3}s", start.elapsed().as_secs_f64());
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

    #[derive(Clone, Copy, Debug)]
    pub enum Gesture {
        Click((f64, f64)),
        Drag((f64, f64), (f64, f64)),
    }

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
                .bind(&queue.handle(), 4..=5, ())
                .expect("org_kde_kwin_fake_input");
            input.authenticate("Mistle probe".into(), "click through the overlay".into());
            Self { queue, input }
        }

        pub fn perform(&mut self, gesture: Gesture) {
            const BTN_LEFT: u32 = 0x110;
            match gesture {
                Gesture::Click((x, y)) => {
                    self.input.pointer_motion_absolute(x, y);
                    self.input.button(BTN_LEFT, 1);
                    self.input.button(BTN_LEFT, 0);
                }
                Gesture::Drag((x0, y0), (x1, y1)) => {
                    self.input.pointer_motion_absolute(x0, y0);
                    self.input.button(BTN_LEFT, 1);
                    self.queue.roundtrip(&mut State).unwrap();
                    // Half a second at 60 Hz, as a hand would.
                    let steps = 30;
                    for i in 1..=steps {
                        let t = f64::from(i) / f64::from(steps);
                        self.input
                            .pointer_motion_absolute(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                        self.queue.roundtrip(&mut State).unwrap();
                        std::thread::sleep(std::time::Duration::from_millis(16));
                    }
                    self.input.button(BTN_LEFT, 0);
                }
            }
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
