//! A window is a floor with a bounded walking span. Only mouse-up can select it.
use super::*;
use effects_core::Window;

// Like SLOTS, with the last lift baked in. Matches cat_vertex.
const CLOSED_WINDOW: u32 = SLOTS as u32 + 1;

#[derive(Clone, Copy)]
pub(super) struct Perch {
    pub(super) id: u32,
    frame: Rect,
    pub(super) span: [f64; 2],
}

impl Perch {
    fn visible(snow: &Snow, view: View<'_>, i: usize, x: f64) -> Option<Self> {
        let Window { id, frame, .. } = view.windows[i];
        let screen = snow.params().screen.map(f64::from);
        if !crate::catches_snow(&frame) || !(52. ..screen[1]).contains(&frame.y) {
            return None;
        }
        let mut left = frame.x.max(0.);
        let mut right = (frame.x + frame.width).min(screen[0]);
        // The lip can be covered only from the front. The body above it
        // needs clear desktop too, since it is drawn behind app windows.
        let behind = snow.params().foreground_balls & (1 << 31) == 0;
        let blockers = view
            .windows
            .iter()
            .enumerate()
            .filter(|(j, w)| *j < i || behind && w.frame.y < frame.y)
            .map(|(_, w)| w.frame)
            .chain(view.dock);
        for r in blockers {
            if r.y > frame.y || r.y + r.height <= frame.y - 52. {
                continue;
            }
            if r.x <= x {
                left = left.max(r.x + r.width);
            } else {
                right = right.min(r.x);
            }
        }
        (left + art::REACH <= x && x <= right - art::REACH).then_some(Self {
            id,
            frame,
            span: [left, right],
        })
    }

    pub(super) fn y(self) -> f64 {
        self.frame.y
    }

    pub(super) fn slot(self, snow: &Snow) -> usize {
        snow.piles()
            .find(|&(id, _, live)| id == self.id && live)
            .map_or(SLOTS, |(_, slot, _)| slot)
    }
}

impl Cat {
    pub(super) fn skips_drag_fade(&self) -> bool {
        self.perch.is_some() || self.closed_window.is_some()
    }

    /// Hosts opt in only when they can bind the window pile after Snow::step.
    pub fn enable_window_perches(&mut self) {
        self.window_perches = true;
    }

    pub(super) fn drop_edge(&self, snow: &Snow, view: View<'_>, [x, y]: [f64; 2]) -> Option<Perch> {
        if !self.window_perches || self.drawing.preview_frame().is_none() {
            return None;
        }
        // The last visible dangling toes include swing. A drag completed
        // between frames still has its original planted footprint.
        let toes = self
            .drawing
            .carried_paws
            .iter()
            .flatten()
            .map(|p| f64::from(p[1]))
            .reduce(f64::max)
            .unwrap_or(0.);
        view.windows.iter().enumerate().find_map(|(i, w)| {
            // Allow a full window pile above the edge and the curled hind
            // paws just below it, but never catch a fall from higher up.
            let gap = w.frame.y - (y + toes);
            if !(-10. ..=14.).contains(&gap) {
                return None;
            }
            Perch::visible(snow, view, i, x)
        })
    }

    pub(super) fn follow_window(
        &mut self,
        snow: &Snow,
        view: View<'_>,
        old: Perch,
    ) -> Option<Perch> {
        self.drawing.frames.as_ref()?;
        let Some(i) = view.windows.iter().position(|w| w.id == old.id) else {
            self.closed_window = snow.fade_window.filter(|&id| id == old.id);
            return None;
        };
        let frame = view.windows[i].frame;
        // Resizing from the left keeps the paws fixed on the remaining edge.
        let dx = if frame.width == old.frame.width {
            frame.x - old.frame.x
        } else {
            0.
        };
        let x = f64::from(self.drawing.uniforms.anchor[0]) + dx;
        let next = Perch::visible(snow, view, i, x)?;
        if !self.schedule.follow_edge(dx, next.span) {
            return None;
        }
        if let Some(land) = &mut self.landing {
            land.from[0] += dx as f32;
            land.from[1] += (next.y() - old.y()) as f32;
        }
        Some(next)
    }

    /// Object simulation precedes snow allocation. Resolve the owner again
    /// before drawing, including the first frame of a newly assigned slot.
    pub fn sync_window_surface(&mut self, snow: &Snow) {
        if let Some(id) = self.closed_window {
            let from = &mut self.drawing.uniforms.from_slot;
            if snow.fade_window == Some(id)
                && *from >= SLOTS as u32
                && self.drawing.frames.is_some()
            {
                *from = CLOSED_WINDOW;
            } else {
                self.closed_window = None;
                if *from == CLOSED_WINDOW {
                    *from = SLOTS as u32;
                }
            }
        }
        if let Some(edge) = self.perch {
            self.drawing
                .window_slot(edge.slot(snow), self.landing.is_some());
        }
    }
}

impl Drawing {
    pub(super) fn window_slot(&mut self, slot: usize, landing: bool) {
        self.uniforms.slot = slot as u32;
        if !landing {
            self.uniforms.from_slot = slot as u32;
        }
    }
}
