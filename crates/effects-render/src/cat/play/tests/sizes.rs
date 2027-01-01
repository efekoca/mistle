//! Drawn twice as large in a world twice as large, she does the very same things. Whatever differs
//! has missed the way from her points to the screen's.
use super::{nap::drowsy, rub::stroll, *};
use crate::FIXED;
use effects_core::visit::{Arrival, Plan};

const SCREEN: [f64; 2] = [1000., 600.];
const DOCK_RECT: Rect = Rect::new(150., 540., 700., 60.);
const SNOW: u32 = 6;
const IDLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 40_000,
    stale: false,
});

/// Where `outcome` has how high the snow lifts her.
const LIFT: usize = 15;

struct Stage {
    size: f64,
    cat: Cat,
    desk: Desk,
    snow: Snow,
    windows: Vec<Window>,
    layer: ObjectLayer,
    idle: Option<IdleSample>,
}

impl Stage {
    fn new(size: f64, dock: Option<Rect>, timing: CatTiming, saved: &[Saved]) -> Self {
        let [width, height] = SCREEN.map(|v| v * size);
        let mut snow = Snow::new(width as f32, height as f32, DENSITIES[0].1, 30.);
        snow.set_dock(dock.map(|d| d.scaled(size)));
        snow.set_dock_glass([0.; 3], 20. * size as f32);
        let mut cat = Cat::sized(17, &snow, timing, size);
        cat.set_frames(Some(testing::ginger_or_fixture()));
        cat.enable_window_perches();
        let saved: Vec<_> = saved
            .iter()
            .map(|s| Saved {
                x: s.x * size,
                radii: s.radii.iter().map(|r| r * size).collect(),
            })
            .collect();
        Self {
            size,
            cat,
            desk: Desk::new(width, height, &saved),
            snow,
            windows: vec![],
            layer: ObjectLayer::Front,
            idle: IDLE,
        }
    }

    fn now(&self) -> f64 {
        self.cat.elapsed_ms / 1000.
    }

    fn on_screen(&self, at: [f64; 2]) -> [f64; 2] {
        at.map(|v| v * self.size)
    }

    fn step(&mut self) {
        self.step_during(&Visit::default());
    }

    fn step_during(&mut self, visit: &Visit) {
        let depth = SNOW * self.size as u32 * FIXED as u32;
        self.snow.step(&self.windows, &[]);
        self.cat.set_bed(&[[depth; COLS]; 2], (&self.snow).into());
        let now = self.now();
        self.snow.step_objects_with_cat(
            &mut self.desk,
            self.layer,
            &self.windows,
            now,
            Some(0),
            Some(Play {
                cat: &mut self.cat,
                idle: self.idle,
                visit,
                plow: &Plow::default(),
            }),
        );
        self.cat.sync_window_surface(&self.snow);
    }

    fn window(&mut self, frame: Rect) {
        self.windows = vec![Window {
            id: 5,
            frame: frame.scaled(self.size),
            seen: 0.,
        }];
    }

    /// Takes hold of her head. Returns where that is from her paws.
    fn press(&mut self) -> [f64; 2] {
        let (visit, plow) = (Visit::default(), Plow::default());
        let target = self
            .cat
            .hit_target(&self.snow, &self.windows, &visit, &plow, None)
            .unwrap();
        let [head, ..] = testing::parts(&self.cat, &target);
        self.desk.set_cat(Some(target));
        assert!(self.desk.grab(head, self.now()));
        [0, 1].map(|i| (head[i] - target.anchor[i]) / self.size)
    }

    fn drag(&mut self, head: [f64; 2], to: [f64; 2]) {
        let at = self.on_screen([to[0] + head[0], to[1] + head[1]]);
        self.desk.drag(at, self.now());
    }

    /// Everything about her that is seen or that something else goes by, in her points.
    fn outcome(&self) -> Vec<f64> {
        let cat = &self.cat;
        let params = self.snow.params();
        let scaled = |v: f32| f64::from(v) / self.size;
        let u = cat.drawing.uniforms();
        let place = cat.place();
        let r = place.space;
        let mut all = vec![
            f64::from(u.slot),
            f64::from(u.from_slot),
            f64::from(u.land_t),
        ];
        all.extend(u.weights.map(f64::from));
        all.extend(u.anchor.into_iter().chain(u.paws).map(scaled));
        all.extend([u.from_dock_x0, u.from_dock_width].map(scaled));
        all.push(scaled(cat.bed.cat_lift(&u, &self.snow)));
        all.extend([r.x, r.y, r.width, r.height].map(|v| v / self.size));
        all.extend(place.seat.map(|x| x / self.size));
        for v in cat.drawing.vertices() {
            all.extend(v.world.map(scaled));
            all.extend([v.opacity, v.feather].map(f64::from));
        }
        for [left, right, bottom, slot] in params.cat_contact {
            all.extend([left, right, bottom].map(scaled));
            all.push(f64::from(slot));
        }
        for [x, slot, near, radius] in params.paw_prints {
            all.extend([scaled(x), f64::from(slot), f64::from(near), scaled(radius)]);
        }
        let boxed = self.desk.cozy_box_base().into_iter().flatten();
        all.extend(boxed.map(|v| v / self.size));
        all
    }
}

/// The same scene at both sizes. `act` comes before each step.
fn play(
    timing: fn() -> CatTiming,
    dock: Option<Rect>,
    saved: &[Saved],
    steps: usize,
    mut act: impl FnMut(&mut Stage, usize),
) -> Vec<State> {
    let mut stages = [1., 2.].map(|size| Stage::new(size, dock, timing(), saved));
    let mut seen = vec![];
    for i in 0..steps {
        let [usual, large] = &mut stages;
        for stage in [&mut *usual, &mut *large] {
            act(stage, i);
            stage.step();
        }
        if i < 30 {
            // `act` may still be setting the scene.
            continue;
        }
        let state = usual.cat.state;
        assert_eq!(state, large.cat.state, "{i}");
        let keys = [&*usual, &*large].map(|s| s.cat.drawing.preview_frame().map(|(key, _)| key));
        assert_eq!(keys[0], keys[1], "{i} {state:?}");
        let [a, b] = [usual.outcome(), large.outcome()];
        // The columns of snow are as wide on both screens, and so their heights are rounded
        // another way. Beside the Dock the floor's snow also thins out over the same width.
        let leaps = usual.cat.drawing.uniforms().land_t < 1.;
        let off = a.iter().zip(&b).enumerate().position(|(i, (a, b))| {
            let lift = i == LIFT && leaps;
            (a - b).abs() > if lift { 0.5 } else { 1e-3 }
        });
        assert!(
            a.len() == b.len() && off.is_none(),
            "{i} {state:?} {off:?} {a:?} {b:?}"
        );
        if seen.last() != Some(&state) {
            seen.push(state);
        }
    }
    seen
}

/// She does all she does of her own accord, and soon.
fn lively() -> CatTiming {
    CatTiming {
        sit_to_loaf: [9_000; 2],
        loaf_to_lie_down: [100; 2],
        sleep_to_wake: [100; 2],
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::default()
    }
}

#[test]
fn a_day_on_the_floor_and_on_the_dock() {
    for dock in [None, Some(DOCK_RECT)] {
        let seen = play(lively, dock, &[], 240 * 30, |stage, i| {
            // The pointer comes by from time to time.
            let t = i as f64 / 30.;
            let [x, y] = stage.cat.drawing.uniforms().anchor.map(f64::from);
            let away = 120. * (t * 0.35).sin() * stage.size;
            stage
                .snow
                .set_pointer(stage.now(), [x + away, y - 40. * stage.size]);
            stage.cat.set_local_hour((i / 1_500) as u8 * 5);
        });
        for state in [State::Walk, State::Turn, State::Loaf, State::Sit] {
            assert!(seen.contains(&state), "{state:?} {seen:?}");
        }
    }
}

#[test]
fn carried_about_and_set_down_on_the_floor_the_dock_and_a_window() {
    // The fixture hangs too high above the ground for that.
    testing::require_cat_frames!();
    let edge = Rect::new(300., 300., 400., 150.);
    for (dock, ground, x) in [
        (None, SCREEN[1], 400.),
        (Some(DOCK_RECT), DOCK_RECT.y, 500.),
        (None, edge.y, 480.),
    ] {
        let mut heads = [[0.; 2]; 2];
        let seen = play(CatTiming::default, dock, &[], 12 * 30, |stage, i| {
            let head = &mut heads[usize::from(stage.size > 1.)];
            if ground == edge.y {
                // It moves on with her.
                let by = 2. * i.saturating_sub(200).min(40) as f64;
                stage.window(Rect::new(edge.x + by, edge.y, edge.width, edge.height));
            }
            // Low enough for her to be down in the least time at both sizes: a fall has no size.
            let over = ground - 9.;
            match i {
                30 => *head = stage.press(),
                31..=60 => {
                    let t = (i - 30) as f64 / 30.;
                    let sway = 30. * (t * 9.).sin();
                    stage.drag(*head, [x + sway * (1. - t), over - 200. * (1. - t)]);
                }
                61 => stage.desk.release(stage.now()),
                _ => {}
            }
        });
        for state in [State::Carried, State::Land, State::Sit] {
            assert!(seen.contains(&state), "{state:?} {seen:?}");
        }
    }
}

#[test]
fn to_sleep_in_the_box_and_out_again() {
    // Beside her, and on the floor beyond an end of the Dock.
    let short = Rect::new(200., 540., 450., 60.);
    for (dock, x, foot) in [
        (None, 600., SCREEN[1]),
        (Some(DOCK_RECT), 600., DOCK_RECT.y),
        (Some(short), 830., SCREEN[1]),
    ] {
        let seen = play(drowsy, dock, &[], 200 * 30, |stage, i| match i {
            0 => stage.desk.set_cozy_box(true),
            // By default it stands further from the Dock's ends the smaller it is.
            1 => {
                let [from, y] = stage.desk.cozy_box_base().unwrap();
                let grip = [from, y - 15. * stage.size];
                assert!(stage.desk.grab(grip, stage.now()));
                let to = stage.on_screen([x, foot - 15.]);
                stage.desk.drag(to, stage.now());
                stage.desk.release(stage.now());
            }
            _ => {}
        });
        let leap = if foot == SCREEN[1] && dock.is_some() {
            State::Vault
        } else {
            State::Hop
        };
        for state in [leap, State::Sleep, State::HopOut] {
            assert!(seen.contains(&state), "{state:?} {seen:?}");
        }
    }
}

#[test]
fn hesper_strokes_her_at_one_size() {
    let mut stage = Stage::new(1., None, CatTiming::default(), &[]);
    let mut visit = Visit::default();
    let mut strokes = 0;
    for i in 0..1250 {
        if i == 30 {
            let plan = Plan::new(SCREEN, None, &[], None, Arrival::Invited).unwrap();
            visit = plan.meet(stage.cat.place(), &[], None).start();
        }
        let hesper = visit.step(1. / 30., SCREEN, None, false);
        stage.snow.set_visit(hesper.as_ref());
        strokes += u32::from(visit.strokes());
        if strokes == 14 {
            stage.cat.set_size(2.);
        }
        stage.step_during(&visit);
        assert!(!visit.reaches_for_cat() || stage.cat.size() == 1., "{i}");
    }
    assert!(strokes > 60, "{strokes}");
    assert_eq!(stage.cat.size(), 2.);
}

#[test]
fn at_the_snowman() {
    let man = Saved {
        x: 620.,
        radii: vec![26., 18., 12.],
    };
    let seen = play(stroll, None, &[man], 100 * 30, |_, _| {});
    assert!(seen.contains(&State::Rub), "{seen:?}");
}
