//! Piles that follow windows from screen to screen. Each screen simulates its own snow; when a
//! window comes onto a screen, its pile is copied there from the screen that last caught snow on it.

use crate::{Pile, Snow, trade};

struct Screen<B> {
    screen: usize,
    piles: Vec<Pile>,
    /// Clean windows still take part in handovers, but have no snow to copy.
    piled: u32,
    heap: [[f32; 4]; crate::SLOTS / 4],
    buffer: B,
}

/// What each screen kept at its last frame. All screens run on one thread, one after another.
pub struct Ledger<B> {
    screens: Vec<Screen<B>>,
}

impl<B> Default for Ledger<B> {
    fn default() -> Self {
        Self {
            screens: Vec::new(),
        }
    }
}

/// Piles a screen takes this frame: window, source buffer, slot and extra height.
pub type Incoming<B> = Vec<(u32, B, usize, f32)>;

impl<B: Clone> Ledger<B> {
    /// Before `screen` steps with `visible` windows on it: which piles its snow adopts, and which
    /// it lets go.
    pub fn before(&self, screen: usize, snow: &mut Snow, visible: &[u32]) -> Incoming<B> {
        let (incoming, release) = self.transfers(screen, visible);
        for id in release {
            snow.hand_over(id);
        }
        for &(id, _, _, height) in &incoming {
            snow.adopting.push((id, height));
        }
        incoming
    }

    /// A source may have swapped buffers, reused its slot or caught more snow during a pause.
    /// Resolve interrupted copies by window ID again before the next CPU step.
    pub fn retry(&self, screen: usize, snow: &mut Snow) -> Vec<(B, usize, usize)> {
        let ids: Vec<_> = snow.adopted().iter().map(|&(id, _)| id).collect();
        if ids.is_empty() {
            return Vec::new();
        }
        let (incoming, _) = self.transfers(screen, &ids);
        for &(id, _, _, height) in &incoming {
            snow.raise(id, height);
        }
        Self::copies(&incoming, snow)
    }

    fn transfers(&self, screen: usize, visible: &[u32]) -> (Incoming<B>, Vec<u32>) {
        let mine = self
            .screens
            .iter()
            .find(|s| s.screen == screen)
            .map_or(&[][..], |s| &s.piles[..]);
        let others: Vec<(usize, &[Pile])> = self
            .screens
            .iter()
            .filter(|s| s.screen != screen)
            .map(|s| (s.screen, &s.piles[..]))
            .collect();
        let (adopt, release) = trade(mine, visible, &others);
        let incoming = adopt
            .into_iter()
            .filter_map(|(id, from, slot)| {
                let from = self.screens.iter().find(|s| s.screen == from)?;
                if from.piled & 1 << slot == 0 {
                    return None;
                }
                Some((id, from.buffer.clone(), slot, from.heap[slot / 4][slot % 4]))
            })
            .collect();
        (incoming, release)
    }

    /// After the step: the copies to make before simulating, as buffer, slot there and slot here.
    pub fn copies(incoming: &Incoming<B>, snow: &Snow) -> Vec<(B, usize, usize)> {
        snow.adopted()
            .iter()
            .filter_map(|&(id, here)| {
                let (_, from, there, _) = incoming.iter().find(|i| i.0 == id)?;
                Some((from.clone(), *there, here))
            })
            .collect()
    }

    /// After `screen` rendered at `now` seconds: what it keeps, with the buffer its piles are in.
    pub fn after(&mut self, screen: usize, snow: &Snow, buffer: B, now: f64) {
        let before = self
            .screens
            .iter()
            .position(|s| s.screen == screen)
            .map(|i| self.screens.swap_remove(i).piles)
            .unwrap_or_default();
        let piles = snow
            .piles()
            .map(|(id, slot, live)| {
                let since = before.iter().find(|p| p.0 == id).map(|p| p.2);
                (
                    id,
                    slot,
                    if live {
                        now
                    } else {
                        since.unwrap_or(f64::NEG_INFINITY)
                    },
                )
            })
            .collect();
        self.screens.push(Screen {
            screen,
            piles,
            piled: snow.piled,
            heap: snow.params.heap,
            buffer,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::{DENSITIES, Rect, Window};

    #[test]
    fn an_interrupted_transfer_follows_the_window_and_never_a_reused_slot() {
        let mut left = Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0);
        let mut right = Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0);
        let mut ledger = Ledger::default();
        let window = Window {
            id: 7,
            frame: Rect::new(200.0, 200.0, 300.0, 100.0),
            seen: 0.0,
        };
        left.step(&[window], &[]);
        ledger.after(0, &left, "original", 1.0);
        let incoming = ledger.before(1, &mut right, &[7]);
        right.step(&[window], &[]);
        assert_eq!(Ledger::copies(&incoming, &right), [("original", 1, 1)]);
        // Right pauses before submitting the copy. Left keeps drawing.
        left.step(&[], &[7]);
        ledger.after(0, &left, "current", 2.0);
        assert_eq!(ledger.retry(1, &mut right), [("current", 1, 1)]);
        left.step(&[Window { id: 8, ..window }], &[]);
        ledger.after(0, &left, "reused", 3.0);
        assert_eq!(left.piles().next(), Some((8, 1, true)));
        assert!(ledger.retry(1, &mut right).is_empty());
    }

    #[test]
    fn a_pile_that_grew_during_the_interruption_brings_its_height() {
        let [mut left, mut right] = [(); 2].map(|_| Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0));
        let mut ledger = Ledger::default();
        let window = Window {
            id: 7,
            frame: Rect::new(200.0, 200.0, 300.0, 100.0),
            seen: 0.0,
        };
        left.step(&[window], &[]);
        ledger.after(0, &left, "low", 1.0);
        ledger.before(1, &mut right, &[7]);
        assert_eq!(right.step(&[window], &[]).heap[0][1], 0.0);
        // A snowman breaks on the window while the other screen is paused.
        left.params.heap[0][1] = 40.0;
        ledger.after(0, &left, "high", 2.0);
        let before = right.heap_generation();
        assert_eq!(ledger.retry(1, &mut right), [("high", 1, 1)]);
        assert_eq!(right.params().heap[0][1], 40.0);
        // A reading from before the copy says nothing about it.
        right.apply_peaks(&[0; crate::SLOTS], before);
        assert_eq!(right.params().heap[0][1], 40.0);
        ledger.retry(1, &mut right);
        assert_eq!(right.step(&[window], &[]).heap[0][1], 40.0);
    }

    #[test]
    fn a_clean_screen_spills_a_transferred_pile_only_once() {
        let mut left = Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0);
        let mut right = Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0);
        let mut ledger = Ledger::default();
        let w = Window {
            id: 7,
            frame: Rect::new(200.0, 200.0, 300.0, 100.0),
            seen: 0.0,
        };
        left.step(&[w], &[]);
        ledger.after(0, &left, "left", 1.0);
        left.set_clean_windows(true);
        left.step(&[], &[7]);
        ledger.after(0, &left, "left", 2.0);

        right.set_clean_windows(true);
        let incoming = ledger.before(1, &mut right, &[7]);
        let p = right.step(&[w], &[]);
        assert_eq!(p.surface[1].shed, crate::SPILL);
        assert_eq!(Ledger::copies(&incoming, &right), [("left", 1, 1)]);
        ledger.after(1, &right, "right", 3.0);

        ledger.before(0, &mut left, &[]);
        assert_eq!(left.step(&[], &[7]).debris, 0);
        ledger.after(0, &left, "left", 4.0);
        assert!(ledger.before(0, &mut left, &[7]).is_empty());
        let p = left.step(&[w], &[]);
        assert_eq!((p.clear_mask, p.debris), (0b10, 0));
    }

    #[test]
    fn a_window_moving_between_screens_copies_its_pile_and_releases_the_old_one() {
        let mut s0 = Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0);
        let mut s1 = Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0);
        let mut ledger: Ledger<&str> = Ledger::default();
        let w = Window {
            id: 7,
            frame: Rect::new(200.0, 200.0, 300.0, 100.0),
            seen: 0.0,
        };

        let in0 = ledger.before(0, &mut s0, &[7]);
        s0.step(&[w], &[]);
        assert!(Ledger::copies(&in0, &s0).is_empty());
        ledger.after(0, &s0, "buf0", 1.0);
        let slot0 = s0.piles().find(|p| p.0 == 7).unwrap().1;

        let in1 = ledger.before(1, &mut s1, &[]);
        s1.step(&[], &[7]);
        assert!(Ledger::copies(&in1, &s1).is_empty());
        ledger.after(1, &s1, "buf1", 1.0);

        let in0 = ledger.before(0, &mut s0, &[]);
        s0.step(&[], &[7]);
        assert!(Ledger::copies(&in0, &s0).is_empty());
        ledger.after(0, &s0, "buf0", 2.0);

        let in1 = ledger.before(1, &mut s1, &[7]);
        let p1 = *s1.step(&[w], &[]);
        let slot1 = s1.piles().find(|p| p.0 == 7).unwrap().1;
        assert_eq!(Ledger::copies(&in1, &s1), vec![("buf0", slot0, slot1)]);
        assert_eq!(p1.clear_mask & (1 << slot1), 0);
        ledger.after(1, &s1, "buf1", 2.0);

        let in0 = ledger.before(0, &mut s0, &[]);
        let p0 = *s0.step(&[], &[7]);
        assert!(Ledger::copies(&in0, &s0).is_empty());
        assert_eq!(p0.surface[slot0].shed, 0.0);
        assert!(s0.piles().next().is_none());
        ledger.after(0, &s0, "buf0", 3.0);
    }
}
