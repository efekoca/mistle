//! Wakes a message loop for a queue, once for all that waits in it.

use std::sync::atomic::{AtomicU8, Ordering};

const IDLE: u8 = 0;
const POSTED: u8 = 1;
const REFUSED: u8 = 2;

/// A full message queue can refuse the wake while Home is busy. It is remembered then, so that
/// the loop looks at the queue by itself.
#[derive(Default)]
pub struct Wake(AtomicU8);

impl Wake {
    /// Called after adding to the queue. `post` says whether the message went out.
    pub fn request(&self, post: impl FnOnce() -> bool) {
        if self.0.swap(POSTED, Ordering::AcqRel) != POSTED && !post() {
            self.0.store(REFUSED, Ordering::Release);
        }
    }

    /// Called before reading the queue.
    pub fn clear(&self) {
        self.0.swap(IDLE, Ordering::AcqRel);
    }

    pub fn was_refused(&self) -> bool {
        self.0.load(Ordering::Acquire) == REFUSED
    }
}

#[cfg(test)]
mod tests {
    use super::Wake;

    #[test]
    fn one_message_stands_for_everything_queued_before_it_is_read() {
        let wake = Wake::default();
        wake.request(|| true);
        wake.request(|| panic!("a second message before the first is read"));
        assert!(!wake.was_refused());
        wake.clear();
        let mut posted = false;
        wake.request(|| {
            posted = true;
            true
        });
        assert!(posted);
    }

    #[test]
    fn a_refused_wake_is_remembered_until_the_queue_is_read() {
        let wake = Wake::default();
        for _ in 0..2 {
            wake.request(|| false);
            assert!(wake.was_refused());
            wake.clear();
            assert!(!wake.was_refused());
        }
    }

    #[test]
    fn later_work_asks_again_after_a_refusal() {
        let wake = Wake::default();
        wake.request(|| false);
        wake.request(|| true);
        assert!(!wake.was_refused());
    }
}
