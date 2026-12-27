//! Resources made on first use. What the system refuses, as when memory runs out, is asked for
//! again a little later.

use std::cell::{Cell, OnceCell};

use effects_core::retry::{RetryBackoff, now_ns};

pub(crate) struct Refusals(Cell<RetryBackoff>);

impl Default for Refusals {
    fn default() -> Self {
        Self(Cell::new(RetryBackoff::REFUSED))
    }
}

impl Refusals {
    pub fn ask<T>(&self, make: impl FnOnce() -> Option<T>) -> Option<T> {
        self.ask_at(now_ns(), make)
    }

    fn ask_at<T>(&self, now: u64, make: impl FnOnce() -> Option<T>) -> Option<T> {
        let mut retry = self.0.get();
        if !retry.is_due(now) {
            return None;
        }
        let made = make();
        if made.is_some() {
            retry.reset();
        } else {
            retry.record_failure(now);
        }
        self.0.set(retry);
        made
    }
}

pub(crate) struct Lazy<T> {
    made: OnceCell<T>,
    refusals: Refusals,
}

impl<T> Default for Lazy<T> {
    fn default() -> Self {
        Self {
            made: OnceCell::new(),
            refusals: Refusals::default(),
        }
    }
}

impl<T> Lazy<T> {
    pub fn get(&self) -> Option<&T> {
        self.made.get()
    }

    pub fn get_or(&self, make: impl FnOnce() -> Option<T>) -> Option<&T> {
        if let Some(made) = self.get() {
            return Some(made);
        }
        let made = self.refusals.ask(make)?;
        Some(self.made.get_or_init(|| made))
    }

    #[cfg(test)]
    pub fn refused() -> Self {
        let lazy = Self::default();
        assert!(lazy.get_or(|| None).is_none());
        lazy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_refused_is_asked_for_again_a_little_later() {
        let refusals = Refusals::default();
        assert_eq!(refusals.ask_at(0, || None::<u8>), None);
        let due = refusals.0.get().next_retry_ns().unwrap();
        let early = refusals.ask_at(due - 1, || -> Option<u8> { panic!("asked too soon") });
        assert_eq!(early, None);
        assert_eq!(refusals.ask_at(due, || Some(7)), Some(7));
        assert_eq!(refusals.ask_at(due, || Some(8)), Some(8));
    }

    #[test]
    fn a_resource_is_made_once() {
        let lazy = Lazy::default();
        assert!(lazy.get().is_none());
        assert_eq!(lazy.get_or(|| Some(7)), Some(&7));
        assert_eq!(lazy.get_or(|| panic!("made twice")), Some(&7));
    }
}
