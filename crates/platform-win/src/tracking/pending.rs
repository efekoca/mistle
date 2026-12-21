//! Bounded WinEvent batches passed from the hook to the message loop.

use crate::geometry::{Coalescer, WindowEvent};

const CAPACITY: usize = 256;

pub(super) struct PendingEvents {
    events: Vec<WindowEvent>,
    lost_at: Option<f64>,
}

impl PendingEvents {
    pub(super) fn new() -> Self {
        Self {
            events: Vec::with_capacity(CAPACITY),
            lost_at: None,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub(super) fn push(&mut self, event: WindowEvent) {
        if self.events.len() == CAPACITY {
            // Keep the latest events and reconcile once instead of allocating in the hook.
            self.events.clear();
            self.lost_at = Some(event.at);
        }
        self.events.push(event);
    }

    pub(super) fn drain(
        &mut self,
        coalescer: &mut Coalescer,
        accept: impl Fn(WindowEvent, Option<u32>) -> bool,
    ) -> u64 {
        if let Some(at) = self.lost_at.take() {
            coalescer.events_lost(at);
        }

        let mut count = 0;
        for event in self.events.drain(..) {
            if accept(event, coalescer.dragging()) {
                coalescer.record_event(event);
                count += 1;
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Action, WindowEventKind::*};

    #[test]
    fn delayed_batch_samples_once_and_uses_the_actual_read_time() {
        let mut batch = PendingEvents::new();
        let mut coalescer = Coalescer::new();
        for at in [0.0, 0.1, 0.2] {
            batch.push(WindowEvent {
                kind: Shown,
                window: 7,
                at,
            });
        }
        assert_eq!(batch.drain(&mut coalescer, |_, _| true), 3);
        assert!(batch.is_empty());
        assert_eq!(coalescer.tick(1.0), Action::EnumerateAll);
        assert_eq!(coalescer.next_deadline(), None);
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: Shown,
                window: 8,
                at: 1.01
            }),
            Action::None
        );
    }

    #[test]
    fn batch_filters_in_order_and_cancels_a_drag_before_sampling() {
        let mut batch = PendingEvents::new();
        let mut coalescer = Coalescer::new();
        for kind in [MoveSizeStart, LocationChanged, Destroyed, LocationChanged] {
            batch.push(WindowEvent {
                kind,
                window: 7,
                at: 1.0,
            });
        }
        let count = batch.drain(&mut coalescer, |event, dragging| {
            event.kind == MoveSizeStart || dragging == Some(event.window)
        });
        assert_eq!(count, 3);
        assert_eq!(coalescer.dragging(), None);
        assert_eq!(coalescer.tick(1.0), Action::EnumerateAll);
        assert_eq!(coalescer.next_deadline(), None);
    }

    #[test]
    fn overflow_recovers_from_lost_drag_end_and_minimise_events() {
        let mut batch = PendingEvents::new();
        let mut coalescer = Coalescer::new();
        coalescer.record_event(WindowEvent {
            kind: MoveSizeStart,
            window: 7,
            at: 0.0,
        });
        for _ in 0..=CAPACITY * 3 {
            batch.push(WindowEvent {
                kind: MinimiseStart,
                window: 7,
                at: 1.0,
            });
        }
        assert_eq!(batch.events.len(), 1);
        assert_eq!(batch.drain(&mut coalescer, |_, _| false), 0);
        assert_eq!(coalescer.dragging(), None);
        assert_eq!(coalescer.tick(1.0), Action::EnumerateAll);
        assert_eq!(coalescer.tick(1.25), Action::EnumerateAll);
        assert_eq!(coalescer.next_deadline(), None);
    }
}
