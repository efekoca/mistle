//! One unclaimed monitor layout per device. Only the UI thread submits layouts.

use std::sync::{Mutex, MutexGuard};

pub(crate) struct Layout<M> {
    pub generation: Option<usize>,
    pub monitors: Vec<M>,
    pub active: Vec<bool>,
}

pub(crate) struct PendingLayout<M>(Mutex<Option<Layout<M>>>);

impl<M> PendingLayout<M> {
    pub fn initial(monitors: Vec<M>, active: Vec<bool>) -> Self {
        Self(Mutex::new(Some(Layout {
            generation: None,
            monitors,
            active,
        })))
    }

    pub fn lock(&self) -> MutexGuard<'_, Option<Layout<M>>> {
        self.0.lock().unwrap_or_else(|err| err.into_inner())
    }

    /// Return true if the renderer already claimed the previous windows and needs a new command.
    pub fn submit(&self, generation: usize, monitors: Vec<M>, active: Vec<bool>) -> bool {
        self.lock()
            .replace(Layout {
                generation: Some(generation),
                monitors,
                active,
            })
            .is_none()
    }
}

/// An acknowledgement covers all older generations, including those skipped while stalled.
pub(crate) fn acknowledge<T>(retiring: &mut Vec<(usize, T)>, generation: usize) {
    retiring.retain(|(id, _)| (id.wrapping_sub(generation) as isize) > 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stalled_renderer_claims_only_the_latest_layout_and_retires_the_old_windows() {
        let pending = PendingLayout::initial(vec![0], vec![false]);
        let initial = pending.lock().take().unwrap();
        let mut retiring = vec![];
        for generation in 1..=1000 {
            if pending.submit(generation, vec![generation], vec![true]) {
                retiring.push((generation, generation - 1));
            }
        }
        assert_eq!(retiring, [(1, initial.monitors[0])]);
        let latest = pending.lock().take().unwrap();
        assert_eq!(latest.monitors, [1000]);
        assert_eq!(latest.active, [true]);
        assert!(pending.lock().is_none());

        // Another change races the acknowledgement, after the renderer claimed generation 1000.
        assert!(pending.submit(1001, vec![1001], vec![false]));
        retiring.push((1001, 1000));
        acknowledge(&mut retiring, latest.generation.unwrap());
        assert_eq!(retiring, [(1001, 1000)]);
        acknowledge(&mut retiring, 1001);
        assert!(retiring.is_empty());
    }

    #[test]
    fn replacement_can_supersede_startup_or_install_but_cannot_cross_devices() {
        let old = PendingLayout::initial(vec![1], vec![]);
        let new = PendingLayout::initial(vec![2], vec![false]);
        assert!(!new.submit(3, vec![3], vec![true]));
        new.lock().as_mut().unwrap().active = vec![false];
        assert_eq!(old.lock().take().unwrap().monitors, [1]);
        let latest = new.lock().take().unwrap();
        assert_eq!(latest.generation, Some(3));
        assert_eq!(latest.monitors, [3]);
        assert_eq!(latest.active, [false]);
    }

    #[test]
    fn retirement_handles_wraparound_and_stale_acknowledgements() {
        let mut retiring = vec![(usize::MAX, "a"), (0, "b"), (1, "c")];
        acknowledge(&mut retiring, 0);
        acknowledge(&mut retiring, usize::MAX);
        assert_eq!(retiring, [(1, "c")]);
    }
}
