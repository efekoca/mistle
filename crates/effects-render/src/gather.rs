//! The pointer and a roller take turns using the same cumulative scoop counter.
use super::*;
use effects_core::ObjectLayer;
use effects_core::objects::{Desk, HitArea, HitKind, NEW_RADIUS, SNOWBALL_AREA, shelf};

const MIN_SPEED: f64 = 40.;
const MAX_SPEED: f64 = 900.;
const MIN_TIME: f64 = 0.5;
const MIN_TRAVEL: f64 = 100.;

#[derive(Default)]
pub(super) struct Gather {
    stroke: Option<Stroke>,
    pub waiting: bool,
    pub quiet: bool,
}

struct Stroke {
    slot: usize,
    base: f64,
    direction: f64,
    start: [f64; 2],
    end: [f64; 2],
    units: u32,
    ball: Option<Ball>,
    pending: bool,
    cancelled: bool,
    finished: bool,
}

impl Gather {
    pub fn cancel(&mut self) {
        if let Some(s) = &mut self.stroke {
            s.cancelled = true;
        }
    }
}

impl Stroke {
    fn progress(&self) -> f64 {
        ((self.end[0] - self.start[0]) / MIN_TIME)
            .min((self.end[1] - self.start[1]).abs() / MIN_TRAVEL)
    }

    fn x(&self) -> f64 {
        self.end[1] + self.direction * (NEW_RADIUS + f64::from(REACH))
    }
}

/// Returns true when `[x, y]` lies inside a fully faded window-drag region.
pub fn faded_at(params: &Params, [x, y]: [f64; 2]) -> bool {
    let [left, top, w, h] = params.fade_rect;
    params.fade >= 1.0
        && (left..=left + w).contains(&(x as f32))
        && (top..=top + h).contains(&(y as f32))
}

/// Returns the windows that occlude desktop objects for `layer` (`Front` objects ignore windows).
pub fn object_windows(layer: ObjectLayer, windows: &[Window]) -> &[Window] {
    if layer == ObjectLayer::Front {
        &[]
    } else {
        windows
    }
}

impl Params {
    pub fn desktop_hover(
        &self,
        desk: &Desk,
        at: [f64; 2],
        windows: &[Window],
        dock: Option<Rect>,
        layer: ObjectLayer,
    ) -> Option<HitArea> {
        let area = desk.hit_area(at, object_windows(layer, windows), dock, layer, false)?;
        // CatTarget already clips the fade, except on a moving or just-closed window.
        if area.kind != HitKind::Cat && layer != ObjectLayer::Front && faded_at(self, at) {
            return None;
        }
        Some(area)
    }
}

impl Snow {
    /// Consume the last completed delta before advancing the desk, so the normal save
    /// notification includes a newly formed ball. None means Metal is still writing.
    pub fn step_objects(
        &mut self,
        desk: &mut Desk,
        layer: ObjectLayer,
        windows: &[Window],
        now: f64,
        scooped: Option<u32>,
    ) -> bool {
        self.step_objects_with_cat(desk, layer, windows, now, scooped, None)
    }

    pub fn step_objects_with_cat(
        &mut self,
        desk: &mut Desk,
        layer: ObjectLayer,
        windows: &[Window],
        now: f64,
        scooped: Option<u32>,
        play: Option<cat::Play<'_>>,
    ) -> bool {
        if desk.holding() {
            self.hide_pointer();
        }
        desk.set_reduce_motion(self.reduce_motion);
        desk.set_clean_windows(self.clean);
        let visible = object_windows(layer, windows);
        self.collect(desk, visible, now, scooped);
        let need_shatter_windows =
            layer == ObjectLayer::Front && !windows.is_empty() && desk.has_flying_snowman();
        if need_shatter_windows {
            desk.set_shatter_windows(Some(windows));
        }
        let (changed, paws) = match play {
            Some(play) => play.step(self, desk, windows, visible, now),
            None => (
                desk.step_on_desktop(f64::from(self.params.dt), self.dock, visible),
                cat::PawPrints::default(),
            ),
        };
        if need_shatter_windows {
            desk.set_shatter_windows(None);
        }
        if desk.take_clear_shatters() {
            self.shatter.clear();
        }
        for id in desk.take_undone_shatters() {
            self.shatter.undo(id);
        }
        for event in desk.take_shatters() {
            self.shatter.enqueue(event, self.snowman_style, layer);
        }
        self.pending_paws = paws;
        self.set_desktop(desk, layer);
        changed
    }

    pub fn set_desktop(&mut self, desk: &mut Desk, layer: ObjectLayer) {
        let (balls, tree) = match layer {
            ObjectLayer::Behind => (0, false),
            ObjectLayer::Moving => (desk.foreground_balls(), desk.dragging_tree()),
            ObjectLayer::Front => (u32::MAX, true),
        };
        let radii = desk.scoop_radii();
        // A drag can start while the last pointer cut is in flight. Leave its paths
        // on the desk until that delta has been consumed.
        let (floor, dock) = if self.gather.waiting {
            (None, None)
        } else {
            (desk.take_scoop(), desk.take_dock_scoop())
        };
        let preview = self
            .gather
            .stroke
            .as_ref()
            .filter(|s| !s.cancelled)
            .and_then(|s| s.ball);
        self.set_objects(desk.balls().chain(preview), floor);
        self.set_dock_scoop(dock);
        let grasp = desk.grasp_index().map_or(0, |i| 1 << i);
        self.set_foreground(balls & !grasp, tree);
        if layer == ObjectLayer::Behind {
            self.set_scoop_radii(radii);
        }
    }

    fn collect(&mut self, desk: &mut Desk, windows: &[Window], now: f64, scooped: Option<u32>) {
        let p = &mut self.params;
        p.gather_slot = SLOTS as u32;
        p.gather_edge = 0;
        p.return_units = 0;
        let state = &mut self.gather;
        state.waiting = false;
        state.quiet = false;
        let pending = state.stroke.as_ref().is_some_and(|s| s.pending);
        if !pending && let Some(units) = scooped {
            desk.gain(scooped_area(units));
        }
        let path = self.pointer_last.zip(self.pointer);
        if state.stroke.is_none() && path.is_none_or(|((_, a), (_, b))| a == b) {
            return;
        }
        let floor = f64::from(p.screen[1]);
        let dock = shelf(self.dock, floor);
        let prev = p.surface[DOCK];
        let stable_dock = dock.is_some_and(|d| {
            d.x as f32 == prev.x0 && d.y as f32 == prev.y && d.width as f32 == prev.width
        });
        let allowed =
            self.pointer.is_some() && desk.scoop_radii() == [0.; 2] && desk.count() < BALLS;
        if let Some(s) = &mut state.stroke {
            // Hold the lip even between pointer samples or while Metal is busy.
            if !s.finished {
                p.gather_edge = (s.slot * COLS) as u32
                    + p.gather_columns[1] as u32
                    + u32::from(s.direction < 0.);
            }
            s.cancelled |= !allowed
                || now - s.end[0] > PAUSE
                || s.slot == DOCK && !stable_dock
                || self
                    .dock
                    .is_some_and(|d| d.contains([s.x(), s.base - NEW_RADIUS]))
                || windows
                    .iter()
                    .any(|w| w.frame.contains([s.x(), s.base - NEW_RADIUS]));
            if s.pending {
                let Some(delta) = scooped else {
                    state.waiting = true;
                    return;
                };
                s.pending = false;
                // A successful contact contributes one extra unit, even on a
                // sub-column step or when the clump has reached its budget.
                if let Some(cut) = delta.checked_sub(1) {
                    s.units += cut;
                    let area = f64::from(s.units) * f64::from(p.surface[s.slot].col_w) / FIXED;
                    if s.units > 0 {
                        s.ball = Some(desk.clump(s.x(), s.base, area, s.ball.map(Ball::seed)));
                    }
                    if !s.cancelled && s.progress() >= 1. && area >= SNOWBALL_AREA {
                        if desk.finish_clump(s.ball.unwrap()) {
                            s.ball = None;
                            s.units = 0;
                            s.finished = true;
                            state.quiet = true;
                        } else {
                            s.cancelled = true;
                        }
                    }
                } else {
                    s.cancelled = true;
                }
            }
            if s.cancelled {
                if s.ball.is_some() {
                    self.return_clump();
                    return;
                }
                state.stroke = None;
            }
        }
        let Some(((t, a), (seen, b))) = path else {
            return;
        };
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let span = seen - t;
        let distance = dx.hypot(dy);
        if distance < STIR || span <= 0. {
            return;
        }
        let direction = dx.signum();
        let x = b[0] + direction * (NEW_RADIUS + f64::from(REACH));
        let slot = [DOCK, 0].into_iter().find(|&slot| {
            let surf = p.surface[slot];
            let base = f64::from(surf.y);
            let height = f64::from(max_height(slot)) + f64::from(p.heap[slot / 4][slot % 4]);
            let left = f64::from(surf.x0);
            let right = left + f64::from(surf.width);
            (slot == 0 || stable_dock)
                && (left..right).contains(&a[0])
                && (left..right).contains(&b[0])
                && x - NEW_RADIUS >= left
                && x + NEW_RADIUS <= right
                && (base - height..=base).contains(&a[1])
                && (base - height..=base).contains(&b[1])
                && !self
                    .dock
                    .is_some_and(|d| d.contains([x, base - NEW_RADIUS]))
                && !windows
                    .iter()
                    .any(|w| w.frame.contains([x, base - NEW_RADIUS]))
        });
        let valid = allowed
            && span <= PAUSE
            && dx.abs() > dy.abs()
            && (MIN_SPEED..=MAX_SPEED).contains(&(distance / span));
        let Some(slot) = slot.filter(|_| valid) else {
            self.return_clump();
            return;
        };
        if state
            .stroke
            .as_ref()
            .is_some_and(|s| s.direction != direction || s.slot != slot)
        {
            self.return_clump();
            return;
        }
        if scooped.is_none() {
            return;
        }
        let surf = p.surface[slot];
        let stroke = state.stroke.get_or_insert(Stroke {
            slot,
            base: f64::from(surf.y),
            direction,
            start: [t, a[0]],
            end: [seen, b[0]],
            units: 0,
            ball: None,
            pending: false,
            cancelled: false,
            finished: false,
        });
        stroke.end = [seen, b[0]];
        if stroke.finished {
            state.quiet |= self.reduce_motion;
            return;
        }
        if let Some(ball) = &mut stroke.ball {
            ball.x = x;
        }
        stroke.pending = true;
        let column =
            |x: f64| (((x as f32 - surf.x0) * surf.inv_col_w) as i32).clamp(0, surf.columns() - 1);
        p.gather_columns = [column(a[0]), column(b[0])];
        // Meter by completed columns so fractional steps don't alternate deep and shallow cuts.
        let crossed = p.gather_columns[1].abs_diff(column(stroke.start[1]));
        let width = f64::from(surf.col_w);
        let covered = f64::from(crossed) * width / (b[0] - stroke.start[1]).abs();
        let budget = (SNOWBALL_AREA * FIXED / width * (stroke.progress() * covered).min(1.)).ceil();
        p.gather_slot = slot as u32;
        p.gather_limit = (budget as u32).saturating_sub(stroke.units);
    }

    fn return_clump(&mut self) {
        let Some(s) = self.gather.stroke.take() else {
            return;
        };
        let Some(ball) = s.ball else { return };
        let p = &mut self.params;
        let slot = if s.slot == DOCK
            && shelf(self.dock, f64::from(p.screen[1]))
                .is_some_and(|d| (d.x..d.x + d.width).contains(&ball.x))
        {
            DOCK
        } else {
            0
        };
        self.gather.quiet = true;
        p.gather_slot = slot as u32;
        p.return_x = ball.x as f32;
        p.return_radius = (2.8 * ball.r) as f32;
        p.return_units = if slot == s.slot {
            s.units
        } else {
            ((s.units as f32 * p.surface[s.slot].col_w / p.surface[slot].col_w).round() as u32)
                .max(1)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::DENSITIES;

    fn setup() -> (Snow, Desk) {
        let mut snow = Snow::new(800., 500., DENSITIES[0].1, 30.);
        snow.set_pointer(0., [100., 499.]);
        snow.step(&[], &[]);
        (snow, Desk::new(800., 500., &[]))
    }

    fn sample(
        snow: &mut Snow,
        desk: &mut Desk,
        t: f64,
        x: f64,
        y: f64,
        delta: Option<u32>,
    ) -> Params {
        snow.set_pointer(t, [x, y]);
        snow.step_objects(desk, ObjectLayer::Behind, &[], t, delta);
        *snow.step(&[], &[])
    }

    #[test]
    fn steady_sweep_packs_once_and_conserves_area_even_with_reduced_motion() {
        for reduced in [false, true] {
            let (mut snow, mut desk) = setup();
            snow.set_reduce_motion(reduced);
            let mut delta = 0;
            let mut total = 0;
            let mut seed = None;
            for i in 1..=13 {
                let t = f64::from(i) * 0.1;
                let p = sample(&mut snow, &mut desk, t, 100. + 200. * t, 499., Some(delta));
                if i <= 5 {
                    assert_eq!(desk.count(), 0);
                    assert_eq!(p.gather_slot, 0);
                    assert_eq!(p.sweep_mask, 0);
                    total += p.gather_limit;
                    delta = 1 + p.gather_limit;
                } else {
                    assert_eq!(desk.count(), 1);
                    assert_eq!(p.gather_slot, SLOTS as u32);
                    delta = 0;
                }
                if i > 1 {
                    assert_eq!(*seed.get_or_insert(p.ball_shape[0][3]), p.ball_shape[0][3]);
                }
                if reduced {
                    assert_eq!(p.debris, 0);
                }
            }
            let ball = desk.balls().next().unwrap();
            assert!(
                (ball.r.powi(2) * std::f64::consts::PI - 0.7 * scooped_area(total)).abs() < 1e-9
            );
            assert!(
                scooped_area(total - 1) < SNOWBALL_AREA && scooped_area(total) >= SNOWBALL_AREA
            );
        }
    }

    #[test]
    fn slow_jitter_flicks_vertical_and_stale_paths_cannot_start() {
        for (t, x, y) in [
            (0.1, 101., 499.),
            (0.1, 200., 499.),
            (0.1, 105., 490.),
            (0.26, 140., 499.),
            (0.1, 120., 450.),
        ] {
            let (mut snow, mut desk) = setup();
            let p = sample(&mut snow, &mut desk, t, x, y, Some(0));
            assert_eq!(p.gather_slot, SLOTS as u32);
        }
    }

    #[test]
    fn short_strokes_return_every_unit_on_pause_reversal_or_loss_of_contact() {
        for (t, x, y) in [
            (0.4, 120., 499.),
            (0.2, 110., 499.),
            (0.2, 140., 470.),
            (0.2, 123., 490.),
            (0.2, 240., 499.),
        ] {
            let (mut snow, mut desk) = setup();
            sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
            let p = sample(&mut snow, &mut desk, t, x, y, Some(1025));
            assert_eq!(p.return_units, 1024);
            assert_eq!(p.return_x, 132.);
            assert_eq!(p.ball_count, 0);
            assert!(desk.saved().is_empty());
        }
    }

    #[test]
    fn cap_preserves_normal_sweep_and_pending_cut_cannot_feed_a_roller() {
        let (mut snow, mut desk) = setup();
        for _ in 0..BALLS {
            assert!(desk.add(300.));
        }
        let p = sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        assert_eq!(p.gather_slot, SLOTS as u32);
        assert_eq!(p.sweep_mask, 1);

        let (mut snow, mut desk) = setup();
        assert!(desk.add(300.));
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        assert!(desk.grab([300., 492.], 0.11));
        desk.drag([330., 492.], 0.12);
        let p = sample(&mut snow, &mut desk, 0.13, 330., 492., None);
        assert_eq!(p.scoop, [0.; 2]);
        let p = sample(&mut snow, &mut desk, 0.16, 330., 492., Some(1001));
        assert_eq!(p.return_units, 1000);
        assert!(p.scoop[0] < p.scoop[1]);
        assert_eq!(desk.balls().next().unwrap().r, NEW_RADIUS);
    }

    #[test]
    fn jitter_short_strokes_pauses_and_mid_stroke_cap_never_create_or_lose_snow() {
        // Back-and-forth jitter at sweeping speed over more than 0.5 s.
        let (mut snow, mut desk) = setup();
        let mut x = 100.;
        let mut dir = 1.;
        let mut delta = 0;
        for i in 1..=12 {
            x += dir * 20.;
            dir = -dir;
            let p = sample(
                &mut snow,
                &mut desk,
                f64::from(i) * 0.1,
                x,
                499.,
                Some(delta),
            );
            delta = if p.gather_slot == 0 && p.return_units == 0 {
                1001
            } else {
                0
            };
        }
        assert_eq!(desk.count(), 0);

        // Short stroke (< 0.5 s and < 100 pt) cannot form a ball even with full area.
        let (mut snow, mut desk) = setup();
        let full = (SNOWBALL_AREA * FIXED / f64::from(COL_W)).ceil() as u32;
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        sample(&mut snow, &mut desk, 0.2, 140., 499., Some(1 + full));
        assert_eq!(desk.count(), 0);
        let p = sample(&mut snow, &mut desk, 0.5, 140., 499., Some(1));
        assert_eq!(p.return_units, full);
        assert_eq!(desk.count(), 0);

        // Hiding the pointer (pause) mid-stroke waits for an in-flight read and returns it all.
        let (mut snow, mut desk) = setup();
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        snow.hide_pointer();
        snow.step_objects(&mut desk, ObjectLayer::Behind, &[], 0.12, None);
        assert_eq!(snow.step(&[], &[]).return_units, 0);
        snow.step_objects(&mut desk, ObjectLayer::Behind, &[], 0.15, Some(2001));
        assert_eq!(snow.step(&[], &[]).return_units, 2000);

        // Reaching the 24-ball cap mid-stroke returns the clump.
        let (mut snow, mut desk) = setup();
        for _ in 0..BALLS - 1 {
            assert!(desk.add(300.));
        }
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        assert!(desk.add(300.));
        let p = sample(&mut snow, &mut desk, 0.2, 140., 499., Some(1501));
        assert_eq!(p.return_units, 1500);
        assert_eq!(desk.count(), BALLS);

        // Reduce Motion keeps normal non-stroke flicks while gathering stays particle-free.
        let (mut snow, mut desk) = setup();
        snow.set_reduce_motion(true);
        let p = sample(&mut snow, &mut desk, 0.1, 220., 499., Some(0));
        assert_eq!(p.gather_slot, SLOTS as u32);
        assert_eq!(p.sweep_mask, 1);
    }
}
