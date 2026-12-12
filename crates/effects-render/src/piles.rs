//! Piles that follow windows from screen to screen. Each screen simulates its own snow; when a
//! window comes onto a screen, its pile is copied there from the screen that last caught snow on it.

use crate::{Pile, Snow, trade};

struct Screen<B> {
    screen: usize,
    piles: Vec<Pile>,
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

/// Piles a screen takes this frame: window, the buffer they are in and the slot there.
pub type Incoming<B> = Vec<(u32, B, usize)>;

impl<B: Clone> Ledger<B> {
    /// Before `screen` steps with `visible` windows on it: which piles its snow adopts, and which
    /// it lets go.
    pub fn before(&self, screen: usize, snow: &mut Snow, visible: &[u32]) -> Incoming<B> {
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
        for id in release {
            snow.hand_over(id);
        }
        adopt
            .into_iter()
            .filter_map(|(id, from, slot)| {
                let from = self.screens.iter().find(|s| s.screen == from)?;
                snow.adopt(id);
                Some((id, from.buffer.clone(), slot))
            })
            .collect()
    }

    /// After the step: the copies to make before simulating, as buffer, slot there and slot here.
    pub fn copies(incoming: &Incoming<B>, snow: &Snow) -> Vec<(B, usize, usize)> {
        snow.adopted()
            .iter()
            .filter_map(|&(id, here)| {
                let (_, from, there) = incoming.iter().find(|i| i.0 == id)?;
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
            buffer,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::{DENSITIES, Rect, Window};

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
