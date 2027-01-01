//! A window is a floor with a bounded walking span. Only mouse-up can select it.
use super::*;
use effects_core::Window;

// Like SLOTS, with the last lift baked in. Matches cat_vertex.
const CLOSED_WINDOW: u32 = SLOTS as u32 + 1;

#[derive(Clone, Copy)]
pub(super) struct Perch {
    pub(super) id: u32,
    frame: Rect,
    reproject: bool,
    pub(super) span: [f64; 2],
}

#[derive(Default)]
pub(super) struct Limits {
    area: Option<Rect>,
    excluded: Vec<u32>,
}

impl Limits {
    pub(super) fn excludes(&self, id: u32) -> bool {
        self.excluded.contains(&id)
    }

    fn visible(&self, world: World<'_>, view: View<'_>, i: usize, x: f64) -> Option<Perch> {
        let Window { id, frame, .. } = view.windows[i];
        let screen = world.screen;
        let area = self.area.map(|area| area.scaled(1. / world.size));
        let area = area.unwrap_or(Rect::new(0., 0., screen[0], screen[1]));
        let bottom = (area.y + area.height).min(screen[1]);
        if !world.catches_snow(&frame)
            || !(area.y.max(0.) + 52. ..bottom).contains(&frame.y)
            || self.excludes(id)
        {
            return None;
        }
        let mut left = frame.x.max(area.x).max(0.);
        let mut right = (frame.x + frame.width)
            .min(area.x + area.width)
            .min(screen[0]);
        // The lip can be covered only from the front. The body above it
        // needs clear desktop too, since it is drawn behind app windows.
        let behind = !world.in_front();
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
        (left + REACH <= x && x <= right - REACH).then_some(Perch {
            id,
            frame,
            reproject: false,
            span: [left, right],
        })
    }
}

impl Perch {
    pub(super) fn y(self) -> f64 {
        self.frame.y
    }

    /// In the points of a cat of another size.
    pub(super) fn rescale(&mut self, by: f64) {
        self.frame = self.frame.scaled(by);
        self.span = self.span.map(|x| x * by);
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
        self.window_perches.get_or_insert_default();
    }

    /// A replacement scene has no valid pile readbacks or paw tracks yet.
    pub fn rebind_display(&mut self, previous_width: f64, width: f64) {
        self.bed = Bed::default();
        self.drawing.clear_footfalls();
        self.pending_paws.clear();
        self.rest = None;
        self.flight = None;
        if let Some(edge) = &mut self.perch {
            edge.reproject = true;
        } else if previous_width != width {
            self.nest = None;
            let size = self.size();
            self.schedule
                .resize_floor(previous_width / size, width / size);
            self.dock_y = None;
        }
    }

    /// Excluded windows still occlude the cat and collect snow.
    pub fn limit_window_perches(&mut self, area: Rect, excluded: &[u32]) {
        if let Some(limits) = &mut self.window_perches {
            limits.area = Some(area);
            excluded.clone_into(&mut limits.excluded);
        }
    }

    pub(super) fn drop_edge(
        &self,
        world: World<'_>,
        view: View<'_>,
        [x, y]: [f64; 2],
    ) -> Option<Perch> {
        let limits = self.window_perches.as_ref()?;
        self.drawing.preview_frame()?;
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
        view.windows
            .iter()
            .enumerate()
            .filter_map(|(i, w)| {
                // Allow a short drop onto the edge and the curled hind paws
                // just below it, without catching a fall from higher up.
                let gap = w.frame.y - (y + toes);
                if !(-10. ..=36.).contains(&gap) {
                    return None;
                }
                limits
                    .visible(world, view, i, x)
                    .map(|perch| (gap.abs(), perch))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, perch)| perch)
    }

    pub(super) fn follow_window(
        &mut self,
        world: World<'_>,
        view: View<'_>,
        old: Perch,
    ) -> Option<Perch> {
        self.drawing.frames.as_ref()?;
        let Some(i) = view.windows.iter().position(|w| w.id == old.id) else {
            self.closed_window = world.snow.fade_window.filter(|&id| id == old.id);
            return None;
        };
        let frame = view.windows[i].frame;
        // Resizing from the left keeps the paws fixed on the remaining edge.
        let anchor = f64::from(self.drawing.uniforms.anchor[0]);
        let dx = if old.reproject {
            let fraction = (anchor - old.frame.x) / old.frame.width;
            let margin = REACH.min(frame.width * 0.5);
            frame.x + (fraction * frame.width).clamp(margin, frame.width - margin) - anchor
        } else if frame.width == old.frame.width {
            frame.x - old.frame.x
        } else {
            0.
        };
        let x = anchor + dx;
        let next = self.window_perches.as_ref()?.visible(world, view, i, x)?;
        if !self.schedule.follow_edge(dx, next.span) {
            return None;
        }
        if dx != 0. {
            self.drawing.footfalls.translate(dx as f32);
            if let Some(rest) = &mut self.rest {
                rest.anchor += dx as f32;
            }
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
