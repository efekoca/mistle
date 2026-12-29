//! How long the user has touched neither the keyboard nor the pointer. The compositor only says
//! when that has lasted a while, so nothing wakes up for it meanwhile.

use std::time::{Duration, Instant};

use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

use super::{Overlay, State};

pub(super) struct Idle {
    notifier: ExtIdleNotifierV1,
    seat: WlSeat,
    /// What was asked for, and when the user last did something if that is so long ago.
    watch: Option<(ExtIdleNotificationV1, Duration)>,
    since: Option<Instant>,
}

impl Idle {
    pub(super) fn new(notifier: ExtIdleNotifierV1, seat: WlSeat) -> Self {
        Self {
            notifier,
            seat,
            watch: None,
            since: None,
        }
    }
}

impl Overlay {
    /// How long the user has done nothing, exact once it is `quiet` or longer and zero before.
    /// `None` where the compositor doesn't tell.
    pub fn idle(&mut self, quiet: Duration) -> Option<Duration> {
        let handle = self.queue.handle();
        let idle = self.state.idle.as_mut()?;
        if idle.watch.as_ref().is_none_or(|(_, asked)| *asked != quiet) {
            let timeout = quiet.as_millis() as u32;
            let watch = idle
                .notifier
                .get_idle_notification(timeout, &idle.seat, &handle, ());
            if let Some((old, _)) = idle.watch.replace((watch, quiet)) {
                old.destroy();
            }
            idle.since = None;
        }
        Some(idle.since.map_or(Duration::ZERO, |since| since.elapsed()))
    }

    /// Nobody asks any more.
    pub fn forget_idle(&mut self) {
        if let Some(idle) = &mut self.state.idle {
            idle.since = None;
            if let Some((watch, _)) = idle.watch.take() {
                watch.destroy();
            }
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for State {
    fn event(
        state: &mut Self,
        from: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(idle) = &mut state.idle else { return };
        let Some((_, quiet)) = idle.watch.as_ref().filter(|(watch, _)| watch == from) else {
            return;
        };
        match event {
            ext_idle_notification_v1::Event::Idled => {
                let now = Instant::now();
                idle.since = Some(now.checked_sub(*quiet).unwrap_or(now));
            }
            ext_idle_notification_v1::Event::Resumed => idle.since = None,
            _ => {}
        }
    }
}

delegate_noop!(State: ignore ExtIdleNotifierV1);
