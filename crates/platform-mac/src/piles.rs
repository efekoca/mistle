//! Piles that follow windows from screen to screen. Each screen simulates its own snow; when a
//! window comes onto a screen, its pile is copied there from the screen that last caught snow on it.

use effects_render::{Pile, Snow, trade};

use crate::snow::{Buffer, Scene};

struct Screen {
    screen: usize,
    piles: Vec<Pile>,
    buffer: Buffer,
}

/// What each screen kept at its last frame. All screens run on one thread, one after another.
#[derive(Default)]
pub(crate) struct Ledger {
    screens: Vec<Screen>,
}

/// Piles a screen takes this frame: window, the buffer they are in and the slot there.
pub(crate) type Incoming = Vec<(u32, Buffer, usize)>;

impl Ledger {
    /// Before `screen` steps with `visible` windows on it: which piles its snow adopts, and which
    /// it lets go.
    pub fn before(&self, screen: usize, snow: &mut Snow, visible: &[u32]) -> Incoming {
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

    /// After the step: the copies its scene makes before simulating, as buffer, slot there and
    /// slot here.
    pub fn copies(incoming: &Incoming, snow: &Snow) -> Vec<(Buffer, usize, usize)> {
        snow.adopted()
            .iter()
            .filter_map(|&(id, here)| {
                let (_, from, there) = incoming.iter().find(|i| i.0 == id)?;
                Some((from.clone(), *there, here))
            })
            .collect()
    }

    /// After `screen` rendered at `now` seconds: what it keeps.
    pub fn after(&mut self, screen: usize, snow: &Snow, scene: &Scene, now: f64) {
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
            buffer: scene.piles(),
        });
    }
}
