//! The shader reads the live pile. Contacts and hit regions share its last completed copy.
use super::*;
use crate::{FIXED, Params, SLOTS, Surface};
use effects_core::objects::SNOW_BINS;

#[derive(Clone, Copy)]
pub struct BedFrame {
    time: f32,
    screen: [f32; 2],
    dock: [f32; 3],
}

impl From<&Params> for BedFrame {
    fn from(p: &Params) -> Self {
        let d = p.surface[DOCK];
        Self {
            time: p.time,
            screen: p.screen,
            dock: [d.x0, d.y, d.width],
        }
    }
}

pub(super) struct Bed {
    pub(super) rows: [[u32; COLS]; 2],
    frame: Option<BedFrame>,
}

impl Default for Bed {
    fn default() -> Self {
        Self {
            rows: [[0; COLS]; 2],
            frame: None,
        }
    }
}

impl Cat {
    pub fn set_bed(&mut self, rows: &[[u32; COLS]; 2], frame: BedFrame) {
        self.bed.rows.copy_from_slice(rows);
        self.bed.frame = Some(frame);
    }

    pub fn wants_bed(&self) -> bool {
        self.needs_bed
    }
}

impl Bed {
    pub(super) fn fresh(&self, p: &Params, slot: usize) -> bool {
        self.frame.is_some_and(|frame| {
            let age = p.time - frame.time;
            (0. ..=2.5 * p.dt).contains(&age)
                && frame.screen == p.screen
                && p.clear_mask & (1 << slot) == 0
                && (slot != DOCK || frame.dock == BedFrame::from(p).dock)
        })
    }

    fn row(&self, slot: usize, surface: Surface, p: &Params) -> Row<'_> {
        Row {
            heights: &self.rows[usize::from(slot == DOCK)],
            surface,
            corner: (slot == DOCK).then_some(p.dock_corner),
        }
    }

    fn lift(&self, u: &Uniforms, snow: &Snow, slot: u32) -> f32 {
        if slot >= SLOTS as u32 {
            return 0.;
        }
        let p = snow.params();
        // During Dock loss the GPU keeps its row but clears the surface uniform.
        let surface = if slot == DOCK as u32 {
            let [x0, width] = if snow.dock().is_some() {
                dock_surface(snow)
            } else {
                [u.from_dock_x0, u.from_dock_width]
            };
            Surface {
                x0,
                ..Surface::with_width(width)
            }
        } else {
            p.surface[0]
        };
        let row = self.row(slot as usize, surface, p);
        let mut height = 0.;
        for (paw, load) in u.paws.into_iter().zip(u.weights) {
            if load > 0. {
                height += load * row.sole_height(u.anchor[0] + paw);
            }
        }
        height - (0.3 * height).clamp(0., 6.)
    }

    pub(super) fn cat_lift(&self, u: &Uniforms, snow: &Snow) -> f32 {
        let lift = self.lift(u, snow, u.slot);
        if u.from_slot != u.slot && u.land_t < 1. {
            let from = self.lift(u, snow, u.from_slot);
            from + (lift - from) * u.land_t
        } else {
            lift
        }
    }

    pub(super) fn snow_top(&self, p: &Params, slot: usize, x: f32) -> f32 {
        self.row(slot, p.surface[slot], p).snow_top(x)
    }

    pub(super) fn crests(&self, p: &Params, x0: f64, width: f64) -> [f64; SNOW_BINS] {
        let mut tops = [f64::INFINITY; SNOW_BINS];
        let step = width / SNOW_BINS as f64;
        for slot in [0, DOCK] {
            let surface = p.surface[slot];
            if surface.width <= 0. || !self.fresh(p, slot) {
                continue;
            }
            let row = self.row(slot, surface, p);
            let mut left = row.snow_top(x0 as f32);
            for (i, top) in tops.iter_mut().enumerate() {
                let mid = row.snow_top((x0 + (i as f64 + 0.5) * step) as f32);
                let right = row.snow_top((x0 + (i + 1) as f64 * step) as f32);
                *top = top.min(f64::from(left.min(mid).min(right)));
                left = right;
            }
        }
        tops
    }
}

struct Row<'a> {
    heights: &'a [u32; COLS],
    surface: Surface,
    corner: Option<[f32; 4]>,
}

impl Row<'_> {
    fn column(&self, c: i32) -> f32 {
        let last = (self.surface.columns() - 1).max(0);
        self.heights[c.clamp(0, last) as usize] as f32 / FIXED as f32
    }

    fn profile(&self, x: f32, height: f32) -> (f32, f32) {
        if let Some([r, end, slope, square]) = self.corner {
            let d = x.min(self.surface.width - x);
            if d <= end {
                return (0., 0.);
            }
            if d < r {
                let t = (d - end) * slope;
                let drop = r - (square - (r - d).powi(2)).max(0.).sqrt();
                return (height * t * t * (3. - 2. * t), drop);
            }
        }
        (height, 0.)
    }

    fn sole_height(&self, x: f32) -> f32 {
        let x = x - self.surface.x0;
        let inv = self.surface.inv_col_w;
        let c = x * inv;
        let radius = (4.5 * effects_core::visit::SCALE as f32 * inv).max(1.);
        let mut sum = 0.;
        let mut weight = 0.;
        for i in -2..=2 {
            let index = c.floor() as i32 + i;
            let t = ((index as f32 + 0.5 - c).abs() / radius).min(1.);
            let w = 1. - t * t * (3. - 2. * t);
            sum += w * self.column(index);
            weight += w;
        }
        let (height, drop) = self.profile(x, sum / weight);
        (height - drop).max(0.)
    }

    fn snow_top(&self, x: f32) -> f32 {
        let x = x - self.surface.x0;
        if !(0. ..=self.surface.width).contains(&x) {
            return f32::INFINITY;
        }
        let u = x * self.surface.inv_col_w - 0.5;
        let c = u.floor() as i32;
        let t = u - u.floor();
        let [p0, p1, p2, p3] = [-1, 0, 1, 2].map(|i| self.column(c + i));
        let a = 0.5 * (p2 - p0);
        let b = p0 - 2.5 * p1 + 2. * p2 - 0.5 * p3;
        let d = 1.5 * (p1 - p2) + 0.5 * (p3 - p0);
        let (height, drop) = self.profile(x, p1 + t * (a + t * (b + t * d)));
        if height > 0.15 {
            self.surface.y + drop - height
        } else {
            f32::INFINITY
        }
    }
}
