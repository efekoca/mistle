//! Clicks, or drags from one point to another, with KWin's fake input.
//!
//! `pointer_probe click <x> <y>` or `pointer_probe drag <x0> <y0> <x1> <y1>`

#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let points: Vec<f64> = args.iter().skip(2).filter_map(|a| a.parse().ok()).collect();
    let gesture = match (args.get(1).map(String::as_str), points.as_slice()) {
        (Some("click"), &[x, y]) => fake::Gesture::Click((x, y)),
        (Some("drag"), &[x0, y0, x1, y1]) => fake::Gesture::Drag((x0, y0), (x1, y1)),
        _ => {
            eprintln!("usage: pointer_probe click <x> <y> | drag <x0> <y0> <x1> <y1>");
            std::process::exit(2);
        }
    };
    let connection = wayland_client::Connection::connect_to_env().expect("Wayland");
    fake::Clicker::new(&connection).perform(gesture);
    println!("{gesture:?} done");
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
    eprintln!("pointer_probe runs on Linux.");
}
