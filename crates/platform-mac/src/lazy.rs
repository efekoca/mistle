//! Resources made on first use. What the system refuses, as when memory runs out, is asked for
//! again a little later.

use std::cell::{Cell, OnceCell};

use effects_core::retry::{RetryBackoff, now_ns};

pub(crate) struct Lazy<T> {
    made: OnceCell<T>,
    retry: Cell<RetryBackoff>,
}

impl<T> Default for Lazy<T> {
    fn default() -> Self {
        Self {
            made: OnceCell::new(),
            retry: Cell::new(RetryBackoff::REFUSED),
        }
    }
}

impl<T> Lazy<T> {
    pub fn get(&self) -> Option<&T> {
        self.made.get()
    }

    pub fn get_or(&self, make: impl FnOnce() -> Option<T>) -> Option<&T> {
        match self.get() {
            None => self.try_at(now_ns(), make),
            made => made,
        }
    }

    fn try_at(&self, now: u64, make: impl FnOnce() -> Option<T>) -> Option<&T> {
        let mut retry = self.retry.get();
        if !retry.is_due(now) {
            return None;
        }
        if let Some(made) = make() {
            return Some(self.made.get_or_init(|| made));
        }
        retry.record_failure(now);
        self.retry.set(retry);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_resource_is_asked_for_again_a_little_later() {
        let lazy = Lazy::default();
        assert!(lazy.try_at(0, || None::<u8>).is_none());
        assert!(lazy.get().is_none());
        let due = lazy.retry.get().next_retry_ns().unwrap();
        assert!(lazy.try_at(due - 1, || panic!("asked too soon")).is_none());
        assert_eq!(lazy.try_at(due, || Some(7)), Some(&7));
        assert_eq!(lazy.get_or(|| panic!("made twice")), Some(&7));
    }
}
