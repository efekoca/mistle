//! Wakes a message loop for a queue, once for all that waits in it.

use std::sync::atomic::{AtomicU64, Ordering};

const IDLE: u64 = 0;
/// Added to a request once its message is out.
const POSTED: u64 = 1;

/// A full message queue can refuse the wake while Home is busy. Until its message is out the loop
/// has to look at the queue by itself.
#[derive(Default)]
pub struct Wake {
    /// An even number for each, so that a message that is out never speaks for a later request.
    requests: AtomicU64,
    last: AtomicU64,
}

impl Wake {
    /// Called after adding to the queue. `post` says whether the message went out.
    pub fn request(&self, post: impl FnOnce() -> bool) {
        if self.last.load(Ordering::Acquire) & POSTED != 0 {
            return;
        }
        let asked = self.requests.fetch_add(2, Ordering::Relaxed) + 2;
        self.last.store(asked, Ordering::Release);
        if post() {
            let _ = self.last.compare_exchange(
                asked,
                asked | POSTED,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }

    /// Called before reading the queue.
    pub fn clear(&self) {
        self.last.swap(IDLE, Ordering::AcqRel);
    }

    /// Whether something waits that no message is sure to come for.
    pub fn needs_a_look(&self) -> bool {
        let last = self.last.load(Ordering::Acquire);
        last != IDLE && last & POSTED == 0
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
        assert!(!wake.needs_a_look());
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
            assert!(wake.needs_a_look());
            wake.clear();
            assert!(!wake.needs_a_look());
        }
    }

    #[test]
    fn the_loop_looks_for_itself_until_the_message_is_out() {
        let wake = Wake::default();
        wake.request(|| {
            assert!(wake.needs_a_look());
            false
        });
        wake.clear();
        // Read before the message for it has come, which then finds nothing.
        wake.request(|| {
            wake.clear();
            true
        });
        assert!(!wake.needs_a_look());
        let mut posted = false;
        wake.request(|| {
            posted = true;
            true
        });
        assert!(posted);
    }

    #[test]
    fn a_message_never_speaks_for_a_later_refused_request() {
        let wake = Wake::default();
        wake.request(|| {
            wake.clear();
            wake.request(|| false);
            true
        });
        assert!(wake.needs_a_look());
    }

    #[test]
    fn later_work_asks_again_after_a_refusal() {
        let wake = Wake::default();
        wake.request(|| false);
        wake.request(|| true);
        assert!(!wake.needs_a_look());
    }
}
