//! The pointer and a roller take turns using the same cumulative scoop counter.
use super::*;
use effects_core::ObjectLayer;
use effects_core::objects::{
    Blade, Desk, HitArea, HitKind, MAX_RADIUS, NEW_RADIUS, SNOWBALL_AREA, TOUCH, ball_snow_area,
    shelf,
};

const MIN_TRAVEL: f64 = 44.;
const HOLD: f64 = 1.0;
const RELEASE: f64 = 0.4;
const OUT_OF_BAND: f64 = 0.25;
/// Seconds an abandoned clump takes to fall apart.
const CRUMBLE: f64 = 0.3;
const FLOOR_BAND: f32 = 36.;
const DOCK_BAND: f32 = 18.;

fn band_height(slot: usize) -> f32 {
    if slot == 0 { FLOOR_BAND } else { DOCK_BAND }
}

fn in_dock(d: Rect, pt: [f64; 2]) -> bool {
    pt[0] >= d.x && pt[0] < d.x + d.width && pt[1] >= d.y && pt[1] <= d.y + d.height
}

/// The row under the floor is the first of a display below, and so on.
pub(super) fn on_screen(pt: [f64; 2], screen: [f64; 2]) -> bool {
    (0..2).all(|i| (0. ..screen[i]).contains(&pt[i]))
}

fn in_band(p: &Params, dock: Option<Rect>, slot: usize, pt: [f64; 2], stable_dock: bool) -> bool {
    if slot == DOCK && !stable_dock {
        return false;
    }
    let surf = p.surface[slot];
    let base = f64::from(surf.y);
    let height = f64::from(band_height(slot)) + f64::from(p.heap[slot / 4][slot % 4]);
    let left = f64::from(surf.x0);
    let right = left + f64::from(surf.width);
    (left..right).contains(&pt[0])
        && (base - height..=base).contains(&pt[1])
        && on_screen(pt, p.screen.map(f64::from))
        && !(slot == 0 && dock.is_some_and(|d| in_dock(d, pt)))
}

#[derive(Default)]
pub(super) struct Gather {
    stroke: Option<Stroke>,
    crumble: Option<Crumble>,
    waiting: bool,
    pub quiet: bool,
}

#[derive(PartialEq)]
enum Phase {
    Packing,
    Rolling(u64),
    Released,
}

struct Stroke {
    slot: usize,
    base: f64,
    direction: f64,
    travel: f64,
    end: [f64; 2],
    progress_at: f64,
    last_in_band: f64,
    unit_area: f64,
    units: u32,
    ball: Option<Ball>,
    phase: Phase,
    lift: f64,
    pending: bool,
    cancelled: bool,
}

/// A clump let go too early. Its snow goes back to the pile over a few frames.
struct Crumble {
    slot: usize,
    area: f64,
    returned: f64,
    ball: Ball,
    ride: f64,
    age: f64,
}

impl Crumble {
    fn gone(&self) -> f64 {
        smooth(self.age / CRUMBLE)
    }

    /// The part still packed; the mound swallows it from below.
    fn preview(&self) -> Preview {
        let gone = self.gone();
        let mut ball = self.ball;
        ball.r *= (1. - gone).sqrt();
        ball.y += self.ball.r - ball.r;
        Preview {
            ball,
            ride: self.ride * (1. - gone),
            cover: self.ride + (1. - self.ride) * gone.sqrt(),
            slot: self.slot,
        }
    }
}

/// The ball in the making, as drawn.
struct Preview {
    ball: Ball,
    ride: f64,
    cover: f64,
    slot: usize,
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Gather {
    pub fn waiting_for_clump(&self) -> bool {
        self.waiting
            && self
                .stroke
                .as_ref()
                .is_some_and(|s| s.phase == Phase::Packing)
    }

    pub fn cancel(&mut self) {
        if let Some(s) = &mut self.stroke {
            s.cancelled = true;
        }
    }

    fn preview(&self) -> Option<Preview> {
        if let Some(c) = &self.crumble {
            return Some(c.preview());
        }
        let s = self.stroke.as_ref()?;
        Some(Preview {
            ball: s.ball?,
            ride: s.ride(),
            cover: s.ride(),
            slot: s.slot,
        })
    }
}

impl Stroke {
    fn area(&self) -> f64 {
        f64::from(self.units) * self.unit_area
    }

    fn tip(&self) -> [f64; 2] {
        [self.end[1], self.base]
    }

    /// Where the finished ball would stand.
    fn x(&self) -> f64 {
        ahead(self.end[1], self.direction)
    }

    /// How much the gathered snow still rides on the pile: none once it is packed into a ball.
    fn ride(&self) -> f64 {
        1. - self.ball.map_or(0., |b| smooth((b.r / NEW_RADIUS).powi(2)))
    }
}

fn ahead(tip: f64, direction: f64) -> f64 {
    tip + direction * (NEW_RADIUS - TOUCH)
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

impl Snow {
    /// What a press at `at` takes hold of in the frame that `set_desktop` was called for. Over a
    /// neighbouring display it belongs to that one.
    pub fn desktop_hover(
        &self,
        desk: &Desk,
        at: [f64; 2],
        windows: &[Window],
        dock: Option<Rect>,
        layer: ObjectLayer,
    ) -> Option<HitArea> {
        let [width, height] = self.params.screen.map(f64::from);
        if !on_screen(at, [width, height]) || desk.places() != self.places {
            return None;
        }
        let mut area = desk.hit_area(at, object_windows(layer, windows), dock, layer, false)?;
        // CatTarget already clips the fade, except on a moving or just-closed window.
        let faded = || layer != ObjectLayer::Front && faded_at(&self.params, at);
        if area.kind != HitKind::Cat && faded() {
            return None;
        }
        let r = &mut area.rect;
        let [right, bottom] = [(r.x + r.width).min(width), (r.y + r.height).min(height)];
        let [left, top] = [r.x, r.y].map(|side| side.max(0.));
        *r = Rect::new(left, top, right - left, bottom - top);
        Some(area)
    }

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
        desk.set_panels(&self.panels);
        let visible = object_windows(layer, windows);
        self.collect(desk, visible, now, scooped);
        desk.plow(self.blade(), f64::from(self.params.dt));
        let need_shatter_windows =
            layer == ObjectLayer::Front && !windows.is_empty() && desk.has_thrown();
        if need_shatter_windows {
            desk.set_shatter_windows(Some(windows));
        }
        let (changed, paws) = match play {
            Some(mut play) => {
                let before = play.cat.coat();
                let result = play.step(self, desk, windows, layer, now);
                play.cat.shed(self, before, layer);
                let size = play.cat.size() as f32;
                self.params.forget_prints = u32::from(size != self.params.cat_size);
                self.params.cat_size = size;
                desk.sort_around(play.cat.drawn());
                result
            }
            None => {
                let changed = desk.step_on_desktop(f64::from(self.params.dt), self.dock, visible);
                desk.sort_around(None);
                (changed, cat::PawPrints::default())
            }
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
        for splat in desk.take_splats() {
            self.shatter.splat(splat, layer, self.reduce_motion);
        }
        self.pending_paws = paws;
        self.set_desktop(desk, layer);
        changed
    }

    fn blade(&self) -> Option<Blade> {
        let p = &self.params;
        (p.plow_slot < SLOTS as u32).then(|| Blade {
            path: p.plow.map(f64::from),
            on_dock: p.plow_slot == DOCK as u32,
        })
    }

    pub fn set_desktop(&mut self, desk: &mut Desk, layer: ObjectLayer) {
        let held = desk.foreground_balls();
        let (balls, tree) = match layer {
            ObjectLayer::Behind => (0, false),
            ObjectLayer::Moving => (held, desk.dragging_tree()),
            ObjectLayer::Front => (u32::MAX, true),
        };
        let radii = desk.scoop_radii();
        // Keep rolling, but merge paths until the previous cut is known. Otherwise
        // two frames could spend the same remaining room in the ball.
        let (floor, dock) = if self.gather.waiting {
            (None, None)
        } else {
            (desk.take_scoop(), desk.take_dock_scoop())
        };
        self.places = desk.places();
        let preview = self.gather.preview();
        self.set_objects(desk.balls().chain(preview.as_ref().map(|p| p.ball)), floor);
        self.set_dock_scoop(dock);
        let radius = radii[0].max(radii[1]);
        if radius > 0. {
            let room = ball_snow_area(MAX_RADIUS) - ball_snow_area(radius);
            let paths = if floor.is_some() && dock.is_some() {
                2.
            } else {
                1.
            };
            self.params.scoop_limit = (room * FIXED / paths).ceil() as u32;
        }
        if let Some(p) = preview {
            let index = desk.count() as f32;
            self.params.clump = [index, p.ride as f32, p.slot as f32, p.cover as f32];
        }
        for (out, g) in self.params.grooves.iter_mut().zip(desk.take_grooves()) {
            // Only a window over the desktop layer can hide the ball.
            let radius = if layer == ObjectLayer::Behind {
                g.radius as f32
            } else {
                0.
            };
            let slot = if g.on_dock { DOCK } else { 0 };
            *out = [g.path[0] as f32, g.path[1] as f32, radius, slot as f32];
        }
        let grasp = desk.grasp_index().map_or(0, |i| 1 << i);
        self.params.held_balls = desk.near_balls() & !grasp;
        self.set_foreground(balls & !grasp, tree);
        self.set_over_dock(desk.over_dock());
        if layer == ObjectLayer::Behind {
            self.set_scoop_radii(radii);
        }
    }

    fn collect(&mut self, desk: &mut Desk, windows: &[Window], now: f64, scooped: Option<u32>) {
        let p = &mut self.params;
        p.gather_slot = SLOTS as u32;
        p.return_units = 0;
        let state = &mut self.gather;
        state.waiting = scooped.is_none();
        state.quiet = false;
        let pending = state.stroke.as_ref().is_some_and(|s| s.pending);
        if !pending && let Some(units) = scooped {
            desk.gain(scooped_area(units));
        }
        if state.crumble.is_some() {
            self.crumble();
            return;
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
        let band = |slot, pt| in_band(p, self.dock, slot, pt, stable_dock);
        let clear = |slot: usize, x: f64| {
            let surf = p.surface[slot];
            let at = [x, f64::from(surf.y) - NEW_RADIUS];
            x - NEW_RADIUS >= f64::from(surf.x0)
                && x + NEW_RADIUS <= f64::from(surf.x0) + f64::from(surf.width)
                && !self.dock.is_some_and(|d| d.contains(at))
                && !windows.iter().any(|w| w.frame.contains(at))
        };
        let packing_allowed = desk.scoop_radii() == [0.; 2] && desk.count() < BALLS;
        let motion = path.filter(|((t, a), (seen, b))| {
            let span = seen - t;
            span > 0. && span <= PAUSE && (b[0] - a[0]).abs() >= STIR
        });
        if let Some(s) = &mut state.stroke {
            let here = self.pointer.is_some_and(|(_, pt)| {
                band(s.slot, pt) && (s.phase == Phase::Packing || pt[1] >= s.lift)
            });
            if here {
                s.last_in_band = now;
            }
            s.cancelled |= self.pointer.is_none()
                || s.slot == DOCK && !stable_dock
                || s.phase == Phase::Packing && (!packing_allowed || !clear(s.slot, s.x()))
                || now - s.last_in_band > OUT_OF_BAND;
            if s.pending {
                let Some(delta) = scooped else {
                    return;
                };
                s.pending = false;
                // The extra unit distinguishes contact from a miss on a bare patch.
                if let Some(cut) = delta.checked_sub(1) {
                    s.progress_at = s.end[0];
                    s.units += cut;
                    if s.units > 0 {
                        s.ball = Some(desk.clump(s.tip(), s.direction, s.area(), s.ball));
                    }
                } else if s.ball.is_none() {
                    s.cancelled = true;
                }
            }
            s.cancelled |= now - s.progress_at > HOLD;
            if !s.cancelled
                && s.travel >= MIN_TRAVEL
                && s.area() >= SNOWBALL_AREA
                && let Some(ball) = s.ball
            {
                if let Some(id) = desk.start_rolling(ball) {
                    s.ball = None;
                    s.phase = Phase::Rolling(id);
                } else {
                    s.cancelled = true;
                }
            }
            state.quiet = true;
            if s.phase != Phase::Packing {
                s.cancelled |= now - s.end[0] > RELEASE;
                let step = motion.filter(|((_, a), (_, b))| {
                    here && a[1] >= s.lift && band(s.slot, *a) && clear(s.slot, b[0])
                });
                let mut dx = 0.;
                if let Some(((_, a), (seen, b))) = step {
                    s.end = [seen, b[0]];
                    s.progress_at = seen;
                    dx = b[0] - a[0];
                }
                if let Phase::Rolling(id) = s.phase
                    && !desk.push_snowball(
                        id,
                        s.end[1],
                        if s.cancelled { 0. } else { dx },
                        f64::from(p.dt),
                    )
                {
                    // The hand escaped. Do not start a second ball in the same sweep.
                    s.phase = Phase::Released;
                }
                if s.cancelled {
                    state.stroke = None;
                }
                return;
            }
            if s.cancelled {
                if s.ball.is_some() {
                    self.return_clump();
                    return;
                }
                state.stroke = None;
                state.quiet = false;
            }
        }
        let Some(((_, a), (seen, b))) = motion else {
            return;
        };
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let direction = dx.signum();
        let x = ahead(b[0], direction);
        let slot = if let Some(s) = &state.stroke {
            if !band(s.slot, a) || !band(s.slot, b) {
                return;
            }
            if !clear(s.slot, x) {
                self.return_clump();
                return;
            }
            s.slot
        } else {
            // A diagonal arrival at a corner or a Dock icon is not a sweep.
            if !packing_allowed || dx.abs() <= dy.abs() || dx.abs() <= 12. * dy {
                return;
            }
            let Some(slot) = [DOCK, 0]
                .into_iter()
                .find(|&slot| band(slot, a) && band(slot, b) && clear(slot, x))
            else {
                return;
            };
            slot
        };
        if state.waiting {
            return;
        }
        let surf = p.surface[slot];
        let stroke = state.stroke.get_or_insert(Stroke {
            slot,
            base: f64::from(surf.y),
            direction,
            travel: 0.,
            end: [seen, a[0]],
            progress_at: seen,
            last_in_band: now,
            // The Dock can change width before the counter comes back.
            unit_area: f64::from(surf.col_w) / FIXED,
            units: 0,
            ball: None,
            pending: false,
            cancelled: false,
            phase: Phase::Packing,
            lift: (a[1].min(b[1]) - 8.).min(f64::from(surf.y) - 12.),
        });
        stroke.travel += dx.abs();
        stroke.end = [seen, b[0]];
        stroke.direction = (stroke.direction + dx / NEW_RADIUS).clamp(-1., 1.);
        if let Some(ball) = &mut stroke.ball {
            ball.push(b[0], stroke.direction);
        }
        stroke.pending = true;
        let column =
            |x: f64| (((x as f32 - surf.x0) * surf.inv_col_w) as i32).clamp(0, surf.columns() - 1);
        p.gather_columns = [column(a[0]), column(b[0])];
        let budget = SNOWBALL_AREA / stroke.unit_area * (stroke.travel / MIN_TRAVEL).min(1.);
        p.gather_slot = slot as u32;
        p.gather_limit = (budget.ceil() as u32).saturating_sub(stroke.units);
    }

    fn return_clump(&mut self) {
        let Some(s) = self.gather.stroke.take() else {
            return;
        };
        let Some(ball) = s.ball else { return };
        self.gather.crumble = Some(Crumble {
            slot: s.slot,
            area: s.area(),
            returned: 0.,
            ball,
            ride: s.ride(),
            age: 0.,
        });
        self.crumble();
    }

    fn crumble(&mut self) {
        let Some(c) = &mut self.gather.crumble else {
            return;
        };
        let p = &mut self.params;
        c.age += f64::from(p.dt);
        let dock = shelf(self.dock, f64::from(p.screen[1]))
            .filter(|d| c.slot == DOCK && (d.x..d.x + d.width).contains(&c.ball.x));
        let (slot, width) = if let Some(d) = dock {
            // The surface in Params is still last frame's.
            let [left, right, ..] = p.dock_glass;
            (
                DOCK,
                Surface::with_width(d.width as f32 - left - right).col_w,
            )
        } else {
            (0, p.surface[0].col_w)
        };
        let unit_area = f64::from(width) / FIXED;
        let units = ((c.area * c.gone() - c.returned) / unit_area).round() as u32;
        c.returned += f64::from(units) * unit_area;
        self.gather.quiet = true;
        if units > 0 {
            p.gather_slot = slot as u32;
            p.return_x = c.ball.x as f32;
            p.return_radius = (2.8 * c.ball.r) as f32;
            p.return_units = units;
        }
        if c.age >= CRUMBLE {
            self.gather.crumble = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::DENSITIES;

    #[test]
    fn a_ball_at_the_edge_leaves_the_clicks_beside_it_to_the_next_display() {
        let (mut snow, mut desk) = setup();
        assert!(desk.add(0.));
        snow.set_desktop(&mut desk, ObjectLayer::Behind);
        let hover = |at| snow.desktop_hover(&desk, at, &[], None, ObjectLayer::Behind);
        let ball = hover([NEW_RADIUS, 499.9]).unwrap().rect;
        assert_eq!([ball.x, ball.y + ball.height], [0., 500.]);
        let middle = 500. - NEW_RADIUS;
        assert_eq!(hover([0.5, middle]).unwrap().rect, ball);
        for beside in [[NEW_RADIUS, 500.], [NEW_RADIUS, 501.], [-0.5, middle]] {
            assert_eq!(hover(beside), None);
        }
    }

    #[test]
    fn nothing_that_came_or_moved_after_the_frame_takes_clicks_in_it() {
        let (mut snow, mut desk) = setup();
        let layer = ObjectLayer::Front;
        let trunk = |desk: &Desk| {
            let [x, y] = desk.tree_base().unwrap();
            [x, y - 60.]
        };
        desk.set_tree(true, false);
        desk.set_cozy_box(true);
        snow.step_objects(&mut desk, layer, &[], 0., None);
        let hover = |snow: &Snow, desk: &Desk, at| snow.desktop_hover(desk, at, &[], None, layer);
        let at = trunk(&desk);
        assert!(hover(&snow, &desk, at).is_some());

        type Change = fn(&mut Desk);
        let changes: [Change; 4] = [
            |desk| desk.set_tree(false, false),
            |desk| desk.set_tree(true, false),
            |desk| desk.set_cozy_box(false),
            |desk| assert!(desk.add(400.)),
        ];
        for change in changes {
            change(&mut desk);
            assert_eq!(hover(&snow, &desk, at), None);
            snow.set_desktop(&mut desk, layer);
        }
        assert!(hover(&snow, &desk, at).is_some());
        desk.set_tree_layout(0.8, 0.);
        assert_eq!(hover(&snow, &desk, at), None);
    }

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

    /// Everything the crumbling clump gives back, starting with the frame in `first`.
    fn crumbled(snow: &mut Snow, desk: &mut Desk, first: &Params) -> u32 {
        let mut total = first.return_units;
        for i in 0..12 {
            snow.step_objects(
                desk,
                ObjectLayer::Behind,
                &[],
                100. + f64::from(i) / 30.,
                None,
            );
            let p = snow.step(&[], &[]);
            assert!(p.return_units == 0 || p.return_x == first.return_x);
            total += p.return_units;
        }
        assert_eq!(snow.params().ball_count as usize, desk.count());
        total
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
                if i <= 3 {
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
    fn turning_a_sweep_grows_one_ball_and_lifting_leaves_it_at_rest() {
        for fps in [30., 60.] {
            let (mut snow, mut desk) = setup();
            snow.set_fps(fps);
            let mut delta = 0;
            let mut packed = 0;
            let mut last = 0.;
            for i in 1..=40 {
                let x = match i {
                    1..=4 => 100. + 6. * f64::from(i),
                    5..=12 => 124. - 6. * f64::from(i - 4),
                    13..=16 => 76.,
                    17..=32 => 76. + 6. * f64::from(i - 16),
                    _ => 172. + 6. * f64::from(i - 32),
                };
                let y = if i > 32 { 475. } else { 498. };
                let t = f64::from(i) / f64::from(fps);
                let p = sample(&mut snow, &mut desk, t, x, y, Some(delta));
                delta = if p.gather_slot == 0 {
                    packed += p.gather_limit;
                    p.gather_limit + 1
                } else if p.scoop[0] < p.scoop[1] {
                    packed += 1200;
                    1200
                } else {
                    0
                };
                assert_eq!(p.return_units, 0);
                if i >= 9 {
                    assert_eq!(desk.count(), 1);
                    let ball = desk.balls().next().unwrap();
                    if i == 12 {
                        assert!(ball.x < x);
                    }
                    if i == 32 {
                        assert!(ball.x > x && ball.r > NEW_RADIUS);
                    }
                    if i > 32 || (13..=16).contains(&i) {
                        assert_eq!(ball.x, last);
                        assert_eq!(delta, 0);
                    } else if i > 9 {
                        assert!((ball.x - last).abs() <= 11.);
                    }
                    last = ball.x;
                }
            }
            let kept = desk.saved();
            assert_eq!(kept.len(), 1);
            assert!(!desk.has_flights());
            assert!((ball_snow_area(kept[0].radii[0]) - scooped_area(packed)).abs() < 1e-8);
        }
    }

    #[test]
    fn a_late_cut_does_not_stop_the_ball_or_spend_its_capacity_twice() {
        let (mut snow, mut desk) = setup();
        let cut = sample(&mut snow, &mut desk, 0.03, 150., 499., Some(0));
        let first = sample(
            &mut snow,
            &mut desk,
            0.06,
            158.,
            499.,
            Some(1 + cut.gather_limit),
        );
        let late = sample(&mut snow, &mut desk, 0.09, 166., 499., None);
        assert!(late.balls[0][0] > first.balls[0][0]);
        assert_eq!(late.scoop, [0.; 2]);
        let next = sample(&mut snow, &mut desk, 0.12, 174., 499., Some(1024));
        assert!(next.scoop[0] < first.balls[0][0] && next.scoop[1] > next.balls[0][0]);
        assert_eq!(next.scoop_limit, first.scoop_limit - 2048);
        sample(&mut snow, &mut desk, 0.15, 182., 499., None);
        let full = sample(
            &mut snow,
            &mut desk,
            0.18,
            190.,
            499.,
            Some(next.scoop_limit.div_ceil(2)),
        );
        assert_eq!(full.balls[0][2], MAX_RADIUS as f32);
        assert_eq!(full.scoop, [0.; 2]);
    }

    #[test]
    fn grabbing_another_object_releases_the_rolling_scoop() {
        let (mut snow, mut desk) = setup();
        assert!(desk.add(600.));
        let p = sample(&mut snow, &mut desk, 0.04, 160., 499., Some(0));
        let p = sample(
            &mut snow,
            &mut desk,
            0.08,
            178.,
            499.,
            Some(p.gather_limit + 1),
        );
        assert!(p.scoop[0] < p.scoop[1]);
        assert!(desk.grab([600., 492.], 0.09));
        for i in 3..=8 {
            let p = sample(
                &mut snow,
                &mut desk,
                0.04 * f64::from(i),
                200.,
                499.,
                Some(0),
            );
            assert_eq!(p.scoop, [0.; 2]);
            assert_eq!(p.gather_slot, SLOTS as u32);
        }
    }

    #[test]
    fn a_stroke_along_the_first_row_of_a_display_below_takes_no_snow() {
        for (y, slot) in [(499., 0), (500., SLOTS as u32)] {
            let (mut snow, mut desk) = setup();
            sample(&mut snow, &mut desk, 0.1, 120., y, Some(0));
            let p = sample(&mut snow, &mut desk, 0.2, 140., y, Some(0));
            assert_eq!((p.gather_slot, p.sweep_mask), (slot, 0), "y {y}");
        }
    }

    #[test]
    fn a_sweep_stopping_on_another_ball_leaves_two_separate_balls() {
        let (mut snow, mut desk) = setup();
        assert!(desk.add(167.));
        let mut delta = 0;
        for (i, x) in [120., 140., 160., 160.].into_iter().enumerate() {
            let t = (i + 1) as f64 / 10.;
            let p = sample(&mut snow, &mut desk, t, x, 499., Some(delta));
            delta = 1 + p.gather_limit;
        }
        let balls: Vec<_> = desk.balls().collect();
        assert_eq!(balls.len(), 2);
        assert!((balls[0].x - balls[1].x).abs() + 0.01 >= balls[0].r + balls[1].r);
    }

    #[test]
    fn a_free_ball_presses_each_stretch_of_snow_it_rolls_over_once() {
        let (mut snow, mut desk) = setup();
        let ball = desk.clump([200., 500.], 1., SNOWBALL_AREA, None);
        assert!(desk.finish_clump(ball, 200.));
        let mut reached = 200. - 4.;
        for i in 0..30 {
            let now = 1. + f64::from(i) / 30.;
            snow.step_objects(&mut desk, ObjectLayer::Behind, &[], now, Some(0));
            let [from, to, radius, slot] = snow.params().grooves[0];
            if from < to {
                assert!((from - reached).abs() < 1e-3, "{from} after {reached}");
                assert_eq!([radius, slot], [ball.r as f32, 0.]);
                reached = to;
            }
            assert_eq!(snow.params().grooves[1], [0.; 4]);
        }
        assert!(!desk.has_flights());
        assert_eq!(reached, desk.balls().next().unwrap().x as f32);
        assert!(reached > 215.);
    }

    #[test]
    fn a_clump_let_go_while_its_last_cut_is_counted_stays_in_sight() {
        let (mut snow, mut desk) = setup();
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        sample(&mut snow, &mut desk, 0.2, 140., 499., Some(1025));
        snow.hide_pointer();
        for (t, reading) in [(0.23, None), (0.27, None), (0.3, Some(1))] {
            snow.step_objects(&mut desk, ObjectLayer::Behind, &[], t, reading);
            assert_eq!(snow.step(&[], &[]).ball_count, 1);
        }
        let p = *snow.params();
        assert_eq!(crumbled(&mut snow, &mut desk, &p), 1024);
    }

    #[test]
    fn a_crumbling_clump_keeps_its_area_when_the_dock_changes() {
        let narrow = Rect::new(0., 430., 1800., 70.);
        for (next, delay) in [(None, 0), (None, 7), (Some(narrow), 0)] {
            let mut snow = Snow::new(3840., 500., DENSITIES[0].1, 30.);
            let mut desk = Desk::new(3840., 500., &[]);
            let dock = snow.dock_towards(Some(Rect::new(0., 430., 3840., 70.)));
            snow.set_dock(dock);
            snow.set_pointer(0., [100., 429.]);
            snow.step(&[], &[]);
            let cut = sample(&mut snow, &mut desk, 0.1, 120., 429., Some(0));
            assert_eq!(cut.gather_slot, DOCK as u32);
            assert!(cut.gather_limit >= 2700);
            let mut returned = 0.;
            for i in 0..delay + 12 {
                let dock = snow.dock_towards(next);
                snow.set_dock(dock);
                let delta = (i >= delay).then_some(if i == delay { 2701 } else { 0 });
                let t = 0.2 + f64::from(i) / 30.;
                let p = sample(&mut snow, &mut desk, t, 120., 429., delta);
                if p.return_units > 0 {
                    let slot = if next.is_some() { DOCK } else { 0 };
                    assert_eq!(p.gather_slot, slot as u32);
                    returned += f64::from(p.return_units) * f64::from(p.surface[slot].col_w);
                }
            }
            let taken = 2700. * f64::from(cut.surface[DOCK].col_w);
            assert!((returned - taken).abs() <= 2., "{returned} of {taken}");
        }
    }

    #[test]
    fn vertical_and_stale_paths_cannot_start() {
        for (t, x, y) in [(0.1, 105., 490.), (0.26, 140., 499.), (0.1, 120., 450.)] {
            let (mut snow, mut desk) = setup();
            let p = sample(&mut snow, &mut desk, t, x, y, Some(0));
            assert_eq!(p.gather_slot, SLOTS as u32);
        }
    }

    #[test]
    fn short_strokes_return_every_unit_only_after_a_long_pause_or_lift() {
        for (t, x, y) in [(1.2, 120., 499.), (0.5, 120., 450.)] {
            let (mut snow, mut desk) = setup();
            sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
            let p = sample(&mut snow, &mut desk, t, x, y, Some(1025));
            assert!((1..200).contains(&p.return_units), "it must not pop");
            assert_eq!(p.ball_count, 1);
            assert_eq!(crumbled(&mut snow, &mut desk, &p), 1024);
            // The snow falls back where the clump was, touching the pointer.
            assert!((p.return_x - 120.).abs() < 7.01, "{}", p.return_x);
            assert!(desk.saved().is_empty());
        }

        // Neutral jitter, slow moments, small back-steps, and brief band exits preserve the clump.
        for (t, x, y) in [
            (0.4, 120., 499.),
            (0.2, 109., 499.),
            (0.2, 240., 499.),
            (0.2, 110., 499.),
            (0.2, 121., 499.),
            (0.2, 123., 490.),
            (0.2, 140., 470.),
            (0.2, 140., 450.),
        ] {
            let (mut snow, mut desk) = setup();
            sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
            let p = sample(&mut snow, &mut desk, t, x, y, Some(1025));
            assert_eq!(p.return_units, 0, "unexpected return at ({t}, {x}, {y})");
            assert_eq!(p.sweep_mask, 0, "unexpected sweep at ({t}, {x}, {y})");
            assert_eq!(p.ball_count, 1, "clump lost at ({t}, {x}, {y})");
        }

        // Leaving the band for more than 0.25 s returns every unit.
        let (mut snow, mut desk) = setup();
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        let p = sample(&mut snow, &mut desk, 0.2, 125., 450., Some(1025));
        assert_eq!((p.return_units, p.ball_count), (0, 1));
        let p = sample(&mut snow, &mut desk, 0.3, 130., 450., Some(0));
        assert_eq!((p.return_units, p.ball_count), (0, 1));
        let p = sample(&mut snow, &mut desk, 0.4, 135., 450., Some(0));
        assert_eq!(crumbled(&mut snow, &mut desk, &p), 1024);
        assert!(desk.saved().is_empty());
    }

    #[test]
    fn sloppy_human_stroke_makes_one_ball_and_conserves_area() {
        // 0.1 s samples with +-3 pt jitter, 15..300 pt/s speeds, a 0.6 s hesitation,
        // a 5 pt back-step, and a drift up to 30 pt above the floor (above 10 pt snow).
        let path: &[(f64, f64)] = &[
            (115.0, 493.0), // 153 pt/s, -3 pt
            (116.5, 493.0), // 15 pt/s
            (118.5, 496.0), // +3 pt vertical jitter
            (138.5, 493.0), // 202 pt/s, -3 pt
            (138.5, 493.0), // hesitation 0.1 s
            (138.5, 493.0), // 0.2 s
            (138.5, 493.0), // 0.3 s
            (138.5, 493.0), // 0.4 s
            (138.5, 493.0), // 0.5 s
            (138.5, 493.0), // 0.6 s
            (153.5, 496.0), // resume after hesitation, +3 pt
            (148.5, 493.0), // 5 pt back-step
            (178.5, 493.0), // 300 pt/s
            (188.5, 470.0), // drift up to 30 pt above floor
            (203.5, 470.0), // horizontal at 30 pt above floor (in 36 pt band, above snow -> delta 0)
            (213.5, 496.0), // dip back into snow
            (233.5, 493.0), // 202 pt/s, -3 pt
            (253.5, 496.0), // 202 pt/s, +3 pt
            (273.5, 493.0), // finish & continue sweeping
            (293.5, 496.0),
        ];
        const SNOW_TOP: f64 = 490.0;
        const PER_COL: u32 = 800; // moderate snow (~3.1 pt cut per column)

        for reduced in [false, true] {
            let mut snow = Snow::new(800., 500., DENSITIES[0].1, 30.);
            snow.set_reduce_motion(reduced);
            snow.set_pointer(0., [100., 496.]);
            snow.step(&[], &[]);
            let mut desk = Desk::new(800., 500., &[]);
            let mut prev = [100., 496.];
            let mut delta = 0u32;
            let mut total = 0u32;
            let mut saw_drift = false;

            for (idx, &(x, y)) in path.iter().enumerate() {
                let t = f64::from((idx + 1) as u32) * 0.1;
                let p = sample(&mut snow, &mut desk, t, x, y, Some(delta));
                assert_eq!(p.return_units, 0, "clump collapsed at step {idx}");
                if reduced {
                    assert_eq!(p.debris, 0);
                }
                if p.gather_slot == 0 {
                    if prev[1] > SNOW_TOP && y > SNOW_TOP {
                        let cols = p.gather_columns[1].abs_diff(p.gather_columns[0]);
                        let cut = p.gather_limit.min(cols * PER_COL);
                        total += cut;
                        delta = 1 + cut;
                    } else {
                        saw_drift = true;
                        delta = 0;
                    }
                } else {
                    delta = 0;
                }
                // Only the hesitation parks the clump.
                if (4..=9).contains(&idx) {
                    assert_eq!(p.ball_count, 1, "clump not parked at step {idx}");
                    assert_eq!(p.gather_slot, SLOTS as u32);
                    assert_eq!(p.sweep_mask, 0);
                }
                prev = [x, y];
            }
            assert!(saw_drift, "30 pt drift sample must enter the 36 pt band");
            assert_eq!(desk.count(), 1);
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
    fn accidental_movement_makes_no_ball_and_loses_no_snow() {
        // Crossing the band diagonally or vertically.
        for &(dx, dy) in &[(0., 15.), (10., 15.), (15., 15.), (-12., 15.)] {
            let mut snow = Snow::new(800., 500., DENSITIES[0].1, 30.);
            snow.set_pointer(0., [200., 455.]);
            snow.step(&[], &[]);
            let mut desk = Desk::new(800., 500., &[]);
            for i in 1..=3 {
                let t = f64::from(i) * 0.1;
                let y = 455. + dy * f64::from(i);
                let p = sample(
                    &mut snow,
                    &mut desk,
                    t,
                    200. + dx * f64::from(i),
                    y,
                    Some(0),
                );
                assert_eq!(p.gather_slot, SLOTS as u32);
                assert_eq!(p.return_units, 0);
            }
            assert_eq!(desk.count(), 0);
        }

        // Even a fast flick needs snow.
        let (mut snow, mut desk) = setup();
        for i in 1..=6 {
            let t = f64::from(i) * 0.1;
            let p = sample(
                &mut snow,
                &mut desk,
                t,
                100. + 100. * f64::from(i),
                499.,
                Some(0),
            );
            assert_eq!(p.gather_slot, 0);
            assert_eq!(p.sweep_mask, 0);
        }
        assert_eq!(desk.count(), 0);

        // Rubbing without enough snow still returns every unit.
        let (mut snow, mut desk) = setup();
        let mut x = 200.;
        let mut delta = 0u32;
        let mut cut = 0u32;
        let mut returned = 0u32;
        for (i, &step) in [30., -15., 30., -15., 30., -15., 30., -15., 0., 0.]
            .iter()
            .enumerate()
        {
            let t = f64::from((i + 1) as u32) * 0.1;
            x += step;
            let p = sample(&mut snow, &mut desk, t, x, 499., Some(delta));
            returned += p.return_units;
            if p.gather_slot == 0 && p.return_units == 0 {
                let c = p.gather_limit.min(2000);
                cut += c;
                delta = 1 + c;
            } else {
                delta = 0;
            }
        }
        // Final timeout returns any remaining clump.
        let p = sample(&mut snow, &mut desk, 2.5, x, 499., Some(delta));
        returned += crumbled(&mut snow, &mut desk, &p);
        assert_eq!(desk.count(), 0);
        assert_eq!(cut, returned);

        // Moving across Dock icons below the Dock's top band never gathers.
        let dock = Rect::new(150., 430., 500., 70.);
        for &(start_x, y) in &[(200., 431.), (200., 465.), (200., 495.), (580., 480.)] {
            let mut snow = Snow::new(800., 500., DENSITIES[0].1, 30.);
            snow.set_dock(Some(dock));
            snow.set_pointer(0., [start_x, y]);
            snow.step(&[], &[]);
            let mut desk = Desk::new(800., 500., &[]);
            for i in 1..=5 {
                let t = f64::from(i) * 0.1;
                let p = sample(
                    &mut snow,
                    &mut desk,
                    t,
                    start_x + 15. * f64::from(i),
                    y,
                    Some(0),
                );
                assert_eq!(
                    p.gather_slot, SLOTS as u32,
                    "gathered on Dock icons at y={y}"
                );
            }
            assert_eq!(desk.count(), 0);
        }

        // Sweeping inside the 18 pt Dock band above the Dock's top edge gathers on DOCK.
        let mut snow = Snow::new(800., 500., DENSITIES[0].1, 30.);
        snow.set_dock(Some(dock));
        snow.set_pointer(0., [200., 414.]);
        snow.step(&[], &[]);
        let mut desk = Desk::new(800., 500., &[]);
        let p = sample(&mut snow, &mut desk, 0.1, 220., 414., Some(0));
        assert_eq!(p.gather_slot, DOCK as u32);
        // Above 18 pt on the Dock cannot start.
        let mut snow = Snow::new(800., 500., DENSITIES[0].1, 30.);
        snow.set_dock(Some(dock));
        snow.set_pointer(0., [200., 411.]);
        snow.step(&[], &[]);
        let p = sample(&mut snow, &mut desk, 0.1, 220., 411., Some(0));
        assert_eq!(p.gather_slot, SLOTS as u32);

        // A stroke that stops for 1.2 s collapses back with no snow lost.
        let (mut snow, mut desk) = setup();
        let mut delta = 0u32;
        let mut cut = 0u32;
        let mut returned = 0u32;
        for i in 1..=2 {
            let t = f64::from(i) / 10.;
            let p = sample(
                &mut snow,
                &mut desk,
                t,
                100. + 20. * f64::from(i),
                499.,
                Some(delta),
            );
            assert_eq!(p.gather_slot, 0);
            let c = p.gather_limit.min(3000);
            cut += c;
            delta = 1 + c;
        }
        for i in 3..=14 {
            let t = f64::from(i) / 10.;
            let p = sample(&mut snow, &mut desk, t, 140., 499., Some(delta));
            delta = 0;
            returned += p.return_units;
            if i <= 12 {
                assert_eq!(p.return_units, 0, "collapsed early at t={t}");
            }
            assert_eq!(p.ball_count, 1);
            if i == 14 {
                returned += crumbled(&mut snow, &mut desk, &p) - p.return_units;
            }
        }
        assert_eq!(desk.count(), 0);
        assert_eq!(cut, returned);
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
        assert!(p.scoop[0] < p.scoop[1]);
        assert_eq!(crumbled(&mut snow, &mut desk, &p), 1000);
        assert_eq!(desk.balls().next().unwrap().r, NEW_RADIUS);
    }

    #[test]
    fn jitter_short_strokes_pauses_and_mid_stroke_cap_never_create_or_lose_snow() {
        // Repeated passes through a nearly empty patch return the full cut.
        let (mut snow, mut desk) = setup();
        let mut x = 100.;
        let mut dir = 1.;
        let mut delta = 0u32;
        let mut cut = 0u32;
        let mut returned = 0u32;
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
            returned += p.return_units;
            if p.gather_slot == 0 && p.return_units == 0 {
                cut += 1000;
                delta = 1001;
            } else {
                delta = 0;
            }
        }
        let p = sample(&mut snow, &mut desk, 2.5, x, 499., Some(delta));
        returned += crumbled(&mut snow, &mut desk, &p);
        assert_eq!(desk.count(), 0);
        assert_eq!(cut, returned);

        // Jitter, small back-steps and a long hold return every unit.
        let (mut snow, mut desk) = setup();
        let mut delta = 0u32;
        let mut cut = 0u32;
        let mut returned = 0u32;
        for (i, &(x, y)) in [
            (120., 499.),
            (122., 495.),
            (114., 495.),
            (118., 495.),
            (130., 495.),
        ]
        .iter()
        .enumerate()
        {
            let t = f64::from((i + 1) as u32) * 0.1;
            let p = sample(&mut snow, &mut desk, t, x, y, Some(delta));
            returned += p.return_units;
            if p.gather_slot == 0 && p.return_units == 0 {
                cut += 1500;
                delta = 1501;
            } else {
                delta = 0;
            }
        }
        // In-flight GPU read across hold expiry waits for delta and returns all units.
        let p = sample(&mut snow, &mut desk, 1.6, 130., 495., None);
        assert_eq!(p.return_units, 0);
        let p = sample(&mut snow, &mut desk, 1.65, 130., 495., Some(delta));
        returned += crumbled(&mut snow, &mut desk, &p);
        assert_eq!(desk.count(), 0);
        assert_eq!(cut, returned);

        // A short stroke cannot form a ball even with full area.
        let (mut snow, mut desk) = setup();
        let full = (SNOWBALL_AREA * FIXED / f64::from(COL_W)).ceil() as u32;
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        sample(&mut snow, &mut desk, 0.2, 140., 499., Some(1 + full));
        assert_eq!(desk.count(), 0);
        let p = sample(&mut snow, &mut desk, 0.5, 140., 499., Some(1));
        assert_eq!((p.return_units, p.ball_count), (0, 1));
        let p = sample(&mut snow, &mut desk, 1.3, 140., 499., Some(0));
        assert_eq!(crumbled(&mut snow, &mut desk, &p), full);
        assert_eq!(desk.count(), 0);

        // Hiding the pointer (pause) mid-stroke waits for an in-flight read and returns it all.
        let (mut snow, mut desk) = setup();
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        snow.hide_pointer();
        snow.step_objects(&mut desk, ObjectLayer::Behind, &[], 0.12, None);
        assert_eq!(snow.step(&[], &[]).return_units, 0);
        snow.step_objects(&mut desk, ObjectLayer::Behind, &[], 0.15, Some(2001));
        let p = *snow.step(&[], &[]);
        assert_eq!(crumbled(&mut snow, &mut desk, &p), 2000);

        // Reaching the 24-ball cap mid-stroke or during a hold returns the clump.
        let (mut snow, mut desk) = setup();
        for _ in 0..BALLS - 1 {
            assert!(desk.add(300.));
        }
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        assert!(desk.add(300.));
        let p = sample(&mut snow, &mut desk, 0.2, 140., 499., Some(1501));
        assert_eq!(crumbled(&mut snow, &mut desk, &p), 1500);
        assert_eq!(desk.count(), BALLS);

        let (mut snow, mut desk) = setup();
        for _ in 0..BALLS - 1 {
            assert!(desk.add(300.));
        }
        sample(&mut snow, &mut desk, 0.1, 120., 499., Some(0));
        sample(&mut snow, &mut desk, 0.2, 120., 499., Some(1501));
        assert!(desk.add(300.));
        let p = sample(&mut snow, &mut desk, 0.3, 120., 499., Some(0));
        assert_eq!(crumbled(&mut snow, &mut desk, &p), 1500);
        assert_eq!(desk.count(), BALLS);

        // Reduce Motion allows even a flick to gather without flinging debris.
        let (mut snow, mut desk) = setup();
        snow.set_reduce_motion(true);
        let p = sample(&mut snow, &mut desk, 0.1, 220., 499., Some(0));
        assert_eq!(p.gather_slot, 0);
        assert_eq!(p.sweep_mask, 0);
        sample(
            &mut snow,
            &mut desk,
            0.13,
            220.,
            499.,
            Some(1 + p.gather_limit),
        );
        assert_eq!(desk.count(), 1);
    }
}
