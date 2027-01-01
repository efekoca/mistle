//! The shader reads the live pile. Contacts and hit regions share its last completed copy.
use super::*;
use crate::{FIXED, Params, SLOTS, Surface};
use effects_core::objects::SNOW_BINS;

#[derive(Clone, Copy)]
pub struct BedFrame {
    frame: u64,
    screen: [f32; 2],
    upper: [f32; 3],
    window: Option<(u32, usize)>,
}

impl From<&Snow> for BedFrame {
    fn from(snow: &Snow) -> Self {
        Self::new(snow.params(), snow.frame(), None)
    }
}

impl BedFrame {
    fn new(p: &Params, frame: u64, window: Option<(u32, usize)>) -> Self {
        let d = p.surface[window.map_or(DOCK, |(_, slot)| slot)];
        Self {
            frame,
            screen: p.screen,
            upper: [d.x0, d.y, d.width],
            window,
        }
    }

    pub fn upper_slot(self) -> usize {
        self.window.map_or(DOCK, |(_, slot)| slot)
    }
}

#[derive(Clone)]
pub(crate) struct Bed {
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
    /// The second row follows the supporting window instead of the Dock.
    pub fn bed_frame(&self, p: &Params, frame: u64) -> BedFrame {
        let slot = self.drawing.uniforms.slot as usize;
        let window = self
            .perch
            .filter(|_| (1..DOCK).contains(&slot))
            .map(|w| (w.id, slot));
        BedFrame::new(p, frame, window)
    }

    pub fn set_bed(&mut self, rows: &[[u32; COLS]; 2], frame: BedFrame) {
        self.bed.rows.copy_from_slice(rows);
        self.bed.frame = Some(frame);
    }

    pub fn wants_bed(&self) -> bool {
        self.needs_bed
    }
}

impl Bed {
    pub(super) fn slots(&self) -> [usize; 2] {
        [0, self.frame.map_or(DOCK, BedFrame::upper_slot)]
    }

    fn matches(
        &self,
        p: &Params,
        current: u64,
        slot: usize,
        max_age: u64,
        owns: impl FnOnce(u32) -> bool,
    ) -> bool {
        let Some(frame) = self.frame else {
            return false;
        };
        if slot >= SLOTS
            || current
                .checked_sub(frame.frame)
                .is_none_or(|age| age > max_age)
            || frame.screen != p.screen
            || p.clear_mask & (1 << slot) != 0
        {
            return false;
        }
        if slot == 0 {
            return true;
        }
        let s = p.surface[slot];
        slot == frame.upper_slot()
            && frame.upper == [s.x0, s.y, s.width]
            && frame
                .window
                .is_none_or(|(id, _)| p.clean_mask & (1 << slot) == 0 && owns(id))
    }

    pub(super) fn fresh(&self, snow: &Snow, slot: usize) -> bool {
        self.shows(snow, slot, 2)
    }

    /// The last copy of this surface, however late the next one is.
    fn known(&self, snow: &Snow, slot: usize) -> bool {
        self.shows(snow, slot, u64::MAX)
    }

    fn shows(&self, snow: &Snow, slot: usize, max_age: u64) -> bool {
        self.matches(snow.params(), snow.frame(), slot, max_age, |id| {
            snow.piles().any(|owner| owner == (id, slot, true))
        })
    }

    pub(crate) fn catch_height(
        &self,
        p: &Params,
        frame: u64,
        slot: usize,
        x: f32,
        owner: Option<u32>,
    ) -> f32 {
        // The shatter pass runs one snow tick after the cat sampled its paws.
        let y = p.surface[slot].y;
        if self.matches(p, frame, slot, 3, |id| Some(id) == owner) {
            self.snow_top(p, slot, x).min(y)
        } else {
            y
        }
    }

    fn row<'a>(&'a self, slot: usize, surface: Surface, params: &'a Params) -> Row<'a> {
        Row {
            heights: &self.rows[usize::from(slot != 0)],
            surface,
            slot,
            params,
        }
    }

    pub(super) fn lift(&self, u: &Uniforms, snow: &Snow, slot: u32) -> f32 {
        if slot >= SLOTS as u32 {
            return 0.;
        }
        let p = snow.params();
        if slot == DOCK as u32 && self.frame.is_some_and(|frame| frame.window.is_some())
            || (1..DOCK as u32).contains(&slot) && !self.known(snow, slot as usize)
        {
            return 0.;
        }
        // During Dock loss the GPU keeps its row but clears the surface uniform.
        let surface = if slot == DOCK as u32 {
            let left = [u.from_dock_x0, u.from_dock_width];
            let [x0, width] = snow
                .dock()
                .map_or(left, |d| [d.x, d.width].map(|v| v as f32));
            Surface {
                x0,
                ..Surface::with_width(width)
            }
        } else {
            p.surface[slot as usize]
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

    /// How far the snow lifts a visitor, as the shader does it, and how far it would at `x`.
    pub(super) fn visitor_lifts(&self, snow: &Snow, x: f32) -> Option<[f32; 2]> {
        let p = snow.params();
        let [left, right, weight, slot] = p.boots;
        let slot = (slot as usize).checked_sub(1)?;
        if !self.fresh(snow, slot) {
            return None;
        }
        let row = self.row(slot, p.surface[slot], p);
        let [left, right, there] = [left, right, x].map(|x| row.sole_height(x));
        Some([left + (right - left) * weight, there].map(|h| (h - 0.35).max(0.)))
    }

    pub(super) fn snow_top(&self, p: &Params, slot: usize, x: f32) -> f32 {
        self.row(slot, p.surface[slot], p).snow_top(x)
    }

    pub(super) fn crests(&self, snow: &Snow, x0: f64, width: f64) -> [f64; SNOW_BINS] {
        let p = snow.params();
        let mut tops = [f64::INFINITY; SNOW_BINS];
        let step = width / SNOW_BINS as f64;
        for slot in self.slots() {
            let surface = p.surface[slot];
            if surface.width <= 0. || !self.known(snow, slot) {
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
    slot: usize,
    params: &'a Params,
}

impl Row<'_> {
    fn column(&self, c: i32) -> f32 {
        let last = (self.surface.columns() - 1).max(0);
        self.heights[c.clamp(0, last) as usize] as f32 / FIXED as f32
    }

    fn profile(&self, x: f32, height: f32) -> (f32, f32) {
        if self.slot == 0 {
            return (height * self.params.floor_share(self.surface.x0 + x), 0.);
        }
        if self.slot == DOCK {
            let [r, end, slope, square] = self.params.dock_corner;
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

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::DENSITIES;

    #[test]
    fn the_floor_thins_out_beside_the_dock() {
        let mut snow = Snow::new(256., 144., DENSITIES[0].1, 60.);
        snow.set_dock(Some(Rect::new(100., 80., 100., 64.)));
        snow.step(&[], &[]);
        let bed = Bed {
            rows: [[10 * FIXED as u32; COLS]; 2],
            frame: Some(BedFrame::from(&snow)),
        };
        for (x, height) in [(60., 10.), (94., 6.), (206., 6.), (240., 10.)] {
            let sole = bed.row(0, snow.params().surface[0], snow.params());
            assert!((sole.sole_height(x) - height).abs() < 1e-3, "{x}");
            assert!((bed.snow_top(snow.params(), 0, x) - 144. + height).abs() < 1e-3);
        }
        assert_eq!(bed.snow_top(snow.params(), 0, 100.), f32::INFINITY);
    }

    #[test]
    fn bed_freshness_keeps_exact_frame_windows_after_days_of_uptime() {
        let mut snow = Snow::new(256., 144., DENSITIES[0].1, 60.);
        // Ten days at 60 fps: f32 time has 0.0625 s ULP (> 3 frames), losing per-frame resolution.
        snow.frame = 10 * 86_400 * 60;
        snow.elapsed = 10. * 86_400.;
        snow.step(&[], &[]);

        let mut bed = Bed {
            rows: [[10 * FIXED as u32; COLS], [0; COLS]],
            frame: Some(BedFrame::from(&snow)),
        };
        let floor = snow.params().surface[0].y;

        for age in 0..=4 {
            assert_eq!(bed.fresh(&snow, 0), age <= 2, "fresh at age={age}");
            let caught = bed.catch_height(snow.params(), snow.frame(), 0, 128., None);
            assert_eq!(caught < floor, age <= 3, "catch_height at age={age}");
            snow.step(&[], &[]);
        }

        // Changing FPS after a pause must keep the same frame window.
        bed.frame = Some(BedFrame::from(&snow));
        snow.set_fps(120.);
        for age in 0..=3 {
            assert_eq!(
                bed.fresh(&snow, 0),
                age <= 2,
                "post-pause fresh at age={age}"
            );
            snow.step(&[], &[]);
        }

        // A readback from a future frame count is never considered fresh.
        let future = BedFrame::new(snow.params(), snow.frame() + 1, None);
        bed.frame = Some(future);
        assert!(!bed.fresh(&snow, 0));
        assert_eq!(
            bed.catch_height(snow.params(), snow.frame(), 0, 128., None),
            floor
        );
    }
}
