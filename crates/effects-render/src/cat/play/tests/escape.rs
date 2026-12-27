use super::*;

pub(super) const SCREEN: [f64; 2] = [1512., 982.];
pub(super) const DOCK_RECT: Rect = Rect::new(340., 916., 832., 66.);
/// The tiles of a Dock that is as wide as it gets shrink for each app that opens.
pub(super) const SHRUNK_DOCK: Rect = Rect::new(340., 919.5, 832., 62.5);
/// Leaves too little of the floor to jump down to.
const LONG_DOCK: Rect = Rect::new(120., 916., 1272., 66.);
/// Leaves a good part of the floor on both sides.
const SHORT_DOCK: Rect = Rect::new(436., 916., 640., 66.);

/// Sets a scene up or takes it to some moment.
type Act<'a> = &'a dyn Fn(&mut Scene);

pub(super) struct Scene {
    pub(super) g: Game,
    pub(super) plow: Plow,
    pub(super) visit: Visit,
    pub(super) windows: Vec<Window>,
    layer: ObjectLayer,
    pub(super) idle: Option<IdleSample>,
}

#[test]
fn the_new_display_bounds_a_fall_from_the_right_edge() {
    let mut s = Scene::new(30, 1090., None);
    s.cling();
    let (width, height) = (756., 491.);
    s.plow.cancel();
    s.g.cat.rebind_display(SCREEN[0], width);
    s.g.snow = Snow::new(width as f32, height as f32, DENSITIES[0].1, 30.);
    s.g.desk.fit(width, height);
    for _ in 0..100 {
        let state = s.step();
        let [x, y] = s.g.cat.drawing.uniforms.anchor.map(f64::from);
        assert!(x <= width && y <= height, "{state:?} {x} {y}");
    }
}

#[test]
fn a_resize_during_the_run_does_not_send_her_off_the_new_screen() {
    let mut s = Scene::new(30, 600., None);
    s.start();
    s.until(State::Dash);
    s.plow.cancel();
    s.g.cat.rebind_display(1512., 756.);
    s.g.snow = Snow::new(756., 982., DENSITIES[0].1, 30.);
    s.g.desk.fit(756., 982.);
    for _ in 0..100 {
        s.step();
        assert!(s.g.cat.drawing.uniforms.anchor[0] <= 756.);
    }
}

impl Scene {
    fn new(fps: usize, x: f64, dock: Option<Rect>) -> Self {
        Self::facing(Facing::Right, fps, x, dock, CatTiming::default)
    }

    pub(super) fn facing(
        facing: Facing,
        fps: usize,
        x: f64,
        dock: Option<Rect>,
        timing: fn() -> CatTiming,
    ) -> Self {
        let [width, height] = SCREEN.map(|v| v as f32);
        let mut snow = Snow::new(width, height, DENSITIES[0].1, fps as f32);
        snow.set_dock(dock);
        let mut cat = Cat::new(17, &snow, timing());
        cat.set_frames(Some(testing::ginger_or_fixture()));
        cat.enable_window_perches();
        cat.schedule = CatSchedule::new(x as u64, x, timing());
        cat.drawing.uniforms.anchor[0] = x as f32;
        let desk = Desk::new(SCREEN[0], SCREEN[1], &[]);
        let mut g = Game { cat, desk, snow };
        g.face(facing);
        let mut scene = Self {
            g,
            plow: Plow::default(),
            visit: Visit::default(),
            windows: vec![],
            layer: ObjectLayer::Front,
            idle: None,
        };
        for _ in 0..fps {
            scene.step();
        }
        scene
    }

    pub(super) fn tree(&mut self, at: [f64; 2]) {
        let desk = &mut self.g.desk;
        desk.set_tree(true, true);
        desk.set_tree_layout(1., 0.);
        desk.step_on_desktop(0., self.g.snow.dock(), &[]);
        let [x, y] = desk.tree_base().unwrap();
        assert!(desk.grab([x, y - 60.], 0.));
        desk.drag([at[0], at[1] - 60.], 0.1);
        desk.release(0.2);
        self.step();
    }

    fn window(&mut self, frame: Rect) {
        self.windows = vec![Window {
            id: 5,
            frame,
            seen: 0.,
        }];
    }

    /// Covers the side of the screen with a panel that is nothing to climb itself.
    pub(super) fn cover_side(&mut self) {
        self.layer = ObjectLayer::Behind;
        self.windows.push(Window {
            id: 9,
            frame: Rect::new(1440., 0., 72., SCREEN[1]),
            seen: 0.,
        });
        self.no_perch(&[9]);
    }

    fn no_perch(&mut self, panels: &[u32]) {
        let screen = Rect::new(0., 0., SCREEN[0], SCREEN[1]);
        self.g.cat.limit_window_perches(screen, panels);
    }

    pub(super) fn step(&mut self) -> State {
        let dt = f64::from(self.g.snow.params().dt);
        let dock = self.g.snow.dock();
        self.plow.step(dt, SCREEN, dock, false, false);
        self.visit.step(dt, SCREEN, dock, false);
        self.g.snow.step_objects_with_cat(
            &mut self.g.desk,
            self.layer,
            &self.windows,
            self.g.cat.elapsed_ms / 1000.,
            Some(0),
            Some(Play {
                cat: &mut self.g.cat,
                idle: self.idle,
                visit: &self.visit,
                plow: &self.plow,
            }),
        );
        self.g.snow.step(&self.windows, &[]);
        self.g.cat.state
    }

    pub(super) fn start(&mut self) {
        self.plow.start(SCREEN, self.g.snow.dock());
        assert!(self.plow.running());
    }

    /// Steps until the cat is in `state`.
    pub(super) fn until(&mut self, state: State) {
        for _ in 0..4000 {
            if self.step() == state {
                return;
            }
        }
        panic!("{:?} never became {state:?}", self.g.cat.state);
    }

    /// Up on the edge, looking back at the plow.
    fn cling(&mut self) {
        self.start();
        self.until(State::Climb);
        while self.g.cat.stage != Stage::Hold {
            self.step();
        }
    }

    /// The head and the body on the screen.
    pub(super) fn parts(&self) -> [[f64; 2]; 2] {
        let d = &self.g.cat.drawing;
        let [x, y] = d.uniforms.anchor.map(f64::from);
        std::array::from_fn(|i| {
            let [dx, dy] = d.parts[i].unwrap().center;
            [x + dx, y + dy]
        })
    }

    /// The way it looks while it follows the plow by eye, in radians from straight down.
    fn gaze(&self) -> Option<f64> {
        let d = &self.g.cat.drawing;
        let (track, phase) = d.current_pose()?;
        let (before, upright) = match track {
            "passIn" => (200., -90f64),
            "passOut" => (220., 90.),
            _ => return None,
        };
        let [cos, sin] = turn(d);
        let lean = sin.atan2(cos) - upright.to_radians();
        Some(((420. * phase - before) / 107.).atan() - lean)
    }

    /// Where its claws are up on the edge. The pose turns around the chest.
    fn claws(&self) -> [f64; 2] {
        let d = &self.g.cat.drawing;
        let chest = d.parts[1].unwrap();
        let ([x, y], [cos, sin]) = (chest.center, turn(d));
        let [ax, ay] = d.uniforms.anchor.map(f64::from);
        [ax + x - cos * x + sin * y, ay + y - sin * x - cos * y]
    }
}

/// The cosine and the sine of the angle the picture is turned by.
fn turn(d: &Drawing) -> [f64; 2] {
    let [top, bottom] = [0, 2].map(|i| d.vertices()[i].world.map(f64::from));
    let [x, y] = [0, 1].map(|i| (bottom[i] - top[i]) / 72.);
    [y, -x]
}

/// Runs one pass of the plow and returns the states the cat went through.
pub(super) fn pass(s: &mut Scene, fps: usize) -> Vec<State> {
    let mut states = vec![s.g.cat.state];
    let mut last = s.parts();
    s.start();
    while s.plow.running() || states.last() != Some(&State::Sit) {
        let state = s.step();
        if states.last() != Some(&state) {
            states.push(state);
            assert!(states.len() < 16, "{states:?}");
        }
        let parts = s.parts();
        for (now, then) in parts.iter().zip(last) {
            let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
            // The poses are sampled at 60 Hz, so a frame may cover up to one more of them.
            assert!(
                moved < 780. / fps as f64 + 8.,
                "{state:?} moved {moved:.1} pt at {fps} fps: {then:?} -> {now:?}"
            );
        }
        last = parts;
        if let Some(plow) = s.plow.bounds() {
            assert!(
                !parts.iter().any(|&at| plow.contains(at)),
                "run over in {state:?}"
            );
        }
    }
    states
}

const ESCAPE: [State; 6] = [
    State::Sit,
    State::Alarm,
    State::Dash,
    State::Leap,
    State::Climb,
    State::Alight,
];
/// Without a run.
const UP: [State; 5] = [
    State::Sit,
    State::Alarm,
    State::Leap,
    State::Climb,
    State::Alight,
];

#[test]
fn the_cat_waits_up_the_tree_until_the_plow_has_gone() {
    for fps in RATES {
        for x in [520., 700., 900.] {
            let mut s = Scene::new(fps, x, Some(DOCK_RECT));
            s.tree([1282., 982.]);
            let states = pass(&mut s, fps);
            assert_eq!(states[..6], ESCAPE, "{fps} fps from {x}");
            let [x, y] = s.g.cat.drawing.uniforms.anchor;
            assert_eq!((y, s.g.cat.state), (916., State::Sit));
            assert!((1000. ..1124.5).contains(&x), "{x}");
            assert!(s.g.cat.flight.is_none());
        }
    }
}

#[test]
fn it_jumps_off_a_dock_with_nothing_to_climb() {
    for (x, fps) in (460..=1040).step_by(29).zip(RATES.into_iter().cycle()) {
        let mut s = Scene::new(fps, f64::from(x), Some(SHORT_DOCK));
        s.tree([1282.6, 982.]);
        assert_eq!(pass(&mut s, fps)[..6], ESCAPE, "{fps} fps from {x}");
        let [x, y] = s.g.cat.drawing.uniforms.anchor;
        assert_eq!((y, s.g.cat.state), (982., State::Sit));
        assert!((1140. ..1230.).contains(&x), "{x}");
    }
}

#[test]
fn from_the_dock_it_gets_to_the_edge_of_the_screen_too() {
    for dock in [DOCK_RECT, SHORT_DOCK] {
        let starts = (dock.x as i32 + 30..(dock.x + dock.width) as i32 - 30).step_by(97);
        for (x, fps) in starts.zip(RATES.into_iter().cycle()) {
            let mut s = Scene::new(fps, f64::from(x), Some(dock));
            assert_eq!(pass(&mut s, fps)[..6], ESCAPE, "{fps} fps from {x}");
            let [x, y] = s.g.cat.drawing.uniforms.anchor;
            assert!(x > 1400. && y == 982., "{x}");
        }
    }
}

#[test]
fn from_a_long_dock_it_leaps_right_at_the_edge_of_the_screen() {
    let mut rates = RATES.into_iter().cycle();
    for (gap, height) in [(12., 66.), (60., 85.), (126., 85.), (160., 66.)] {
        let dock = Rect::new(gap, 982. - height, 1512. - 2. * gap, height);
        let end = dock.x + dock.width;
        for from in [50., 58., 90., 210., 400., 700., dock.width - 60.] {
            let fps = rates.next().unwrap();
            let mut s = Scene::new(fps, end - from, Some(dock));
            s.g.snow.set_dock_glass([0.; 3], 27.5);
            let name = format!("{gap} pt beside the Dock, {from} from its end at {fps} fps");
            s.start();
            s.until(State::Leap);
            let leap = f64::from(s.g.cat.drawing.uniforms.anchor[0]);
            if s.g.cat.drawing.uniforms.anchor[1] as f64 == dock.y {
                // Off the flat part of the Dock, as long as there is room to run.
                assert!(from < 120. || leap <= end - 28., "{name}: {leap}");
            } else {
                assert!(gap == 160. && leap > end, "{name}: {leap}");
            }
            s.plow.cancel();

            let mut s = Scene::new(fps, end - from, Some(dock));
            let states = pass(&mut s, fps);
            // Close to the edge, or to the end of the Dock, it does without a run-up.
            let close = from < 76. || gap + from < 118.;
            assert!(
                states[..6] == ESCAPE || close && states[..5] == UP,
                "{name}: {states:?}"
            );
            let [x, y] = s.g.cat.drawing.uniforms.anchor.map(f64::from);
            assert!(
                y == 982. || (x, y) == (end - 48., dock.y),
                "{name}: {x} {y}"
            );
        }
    }
}

#[test]
fn from_the_floor_beside_the_dock_it_runs_as_well() {
    let starts = (130..=400).step_by(27).chain((1100..=1390).step_by(29));
    for (x, fps) in starts.zip(RATES.into_iter().cycle()) {
        let mut s = Scene::new(fps, f64::from(x), Some(SHORT_DOCK));
        s.tree([1282.6, 982.]);
        assert_eq!(s.g.cat.drawing.uniforms.anchor[1], 982.);
        s.start();
        s.until(State::Climb);
        // The edge is on one side of it and the Dock on the other, or both on the same.
        let [_, [body, _]] = s.parts();
        let out = (s.claws()[0] > body) == (body > 1076.);
        while s.g.cat.stage != Stage::Exit {
            assert_eq!(s.step(), State::Climb, "{fps} fps from {x}");
            if s.g.cat.stage == Stage::Hold {
                let track = s.g.cat.drawing.current_track().unwrap();
                assert_eq!(track.ends_with("Out"), out, "{track} from {x}");
            }
        }
        assert_eq!(s.plow.sight(), None, "{fps} fps from {x}");
        // It hasn't waited for the fir behind that to close.
        assert!(s.plow.running());
        s.until(State::Sit);
        assert_eq!(s.g.cat.drawing.uniforms.anchor[1], 982.);
        for _ in 0..3 * fps {
            assert!(!matches!(s.step(), State::Alarm | State::Startled));
        }
    }
}

#[test]
fn a_window_or_the_edge_of_the_screen_does_as_well_as_a_tree() {
    for fps in [15, 60] {
        let mut s = Scene::new(fps, 600., Some(DOCK_RECT));
        s.window(Rect::new(900., 300., 500., 590.));
        assert_eq!(pass(&mut s, fps)[..6], ESCAPE);
        // The floor, and a taskbar as wide as the screen.
        for lane in [None, Some(TASKBAR)] {
            let mut s = Scene::new(fps, 600., lane);
            assert_eq!(pass(&mut s, fps)[..6], ESCAPE, "{lane:?}");
            let [x, y] = s.g.cat.drawing.uniforms.anchor;
            assert!(x > 1400. && y == lane.map_or(982., |bar| bar.y as f32));
        }
    }
}

#[test]
fn it_holds_on_above_the_plow_and_out_of_the_snow() {
    let mut s = Scene::new(60, 700., Some(DOCK_RECT));
    s.tree([1282., 982.]);
    s.cling();
    let u = &s.g.cat.drawing.uniforms;
    assert_eq!((u.slot, u.land_t), (SLOTS as u32, 1.));
    let [head, body] = s.parts();
    assert!(
        head[1] < 916. - 120. && body[1] < 916. - 85.,
        "{head:?} {body:?}"
    );
    // Upright beside the trunk, on the side it came from.
    assert!(head[0] < 1282. && (head[0] - body[0]).abs() < 24.);
    assert!(s.g.cat.wants_bed());
    // Nothing presses paws into the snow from up there.
    s.g.cat.pending_paws.clear();
    for _ in 0..60 {
        s.step();
        assert!(s.g.cat.pending_paws.is_empty());
    }
}

/// Where the cat sits, a window on one side of it, and the way the cat faces up on that.
const WALLS: [(f64, Rect, Facing); 2] = [
    (600., Rect::new(900., 300., 500., 590.), Facing::Right),
    (900., Rect::new(300., 300., 400., 590.), Facing::Left),
];

/// The side of the window it climbs.
fn edge(window: Rect, side: Facing) -> f64 {
    window.x + f64::from(u8::from(side == Facing::Left)) * window.width
}

#[test]
fn its_eyes_follow_the_plow_while_its_claws_slip() {
    for fps in [15, 30, 60] {
        for (x, window, side) in WALLS {
            let mut s = Scene::new(fps, x, Some(DOCK_RECT));
            s.window(window);
            s.cling();
            let top = s.claws()[1];
            let (track, before) = match side {
                Facing::Right => ("passIn", 200.),
                Facing::Left => ("passOut", 220.),
            };
            let mut last = top;
            let mut frames = 0;
            while s.step() == State::Climb && s.g.cat.stage == Stage::Hold {
                frames += 1;
                let y = s.claws()[1];
                assert!(y > last - 0.01, "{fps} fps {side:?}: up again");
                last = y;
                // It has its eyes on the middle of the plow as soon as it has settled.
                if frames > 6 * fps / 5 {
                    let way = (s.plow.sight().unwrap() - s.parts()[0][0] + before) / 420.;
                    let (shown, phase) = s.g.cat.drawing.current_pose().unwrap();
                    assert_eq!(shown, track);
                    let lag = way.min(1.) - phase;
                    assert!(
                        lag.abs() < 0.08,
                        "{fps} fps {side:?}: {phase:.2} at {way:.2}"
                    );
                }
            }
            assert!(frames > 2 * fps && (21. ..25.).contains(&(last - top)));
        }
    }
}

#[test]
fn it_slides_down_and_jumps_off_in_one_go() {
    for fps in RATES {
        for (x, window, side) in WALLS {
            let mut s = Scene::new(fps, x, Some(DOCK_RECT));
            s.window(window);
            s.cling();
            while s.g.cat.stage == Stage::Hold {
                s.step();
            }
            let mut last = s.claws()[1];
            while s.step() == State::Climb {
                let y = s.claws()[1];
                assert!(y > last, "{fps} fps {side:?}: {last} -> {y}");
                last = y;
            }
            // Free fall between the push and the lane, never through it.
            let body = |s: &Scene| {
                let d = &s.g.cat.drawing;
                let [a, b] = [1, 2].map(|i| d.parts[i].unwrap().center);
                f64::from(d.uniforms.anchor[1]) + 0.5 * (a[1] + b[1])
            };
            let dt = 1. / fps as f64;
            let mut path = vec![];
            while s.g.cat.drawing.uniforms.land_t < 1. {
                if s.g.cat.drawing.uniforms.land_t > 0. {
                    path.push(body(&s));
                }
                assert_eq!(s.step(), State::Alight);
            }
            for w in path.windows(3) {
                // The schedule counts in whole milliseconds.
                let bend = w[2] - 2. * w[1] + w[0];
                assert!((bend - 1800. * dt * dt).abs() < 1., "{fps} fps: {bend}");
            }
            let [x, y] = s.g.cat.drawing.uniforms.anchor.map(f64::from);
            let lands = edge(window, side) - side.sign() * 52.;
            assert!(y == 916. && (x - lands).abs() < 0.01, "{x} {y}");
            // Its head points away from the edge now.
            assert!((s.parts()[0][0] - x) * side.sign() < 0.);
        }
    }
}

#[test]
fn it_comes_down_once_the_plow_is_out_of_sight() {
    let dock = Some(DOCK_RECT);
    let window = |x, width| move |s: &mut Scene| s.window(Rect::new(x, 300., width, 590.));
    let tree = |x| move |s: &mut Scene| s.tree([x, 982.]);
    // Edges that the plow doesn't get far past, and the slides from there.
    let scenes: [(f64, Option<Rect>, Act, [&str; 2]); 5] = [
        (700., dock, &window(1252., 260.), ["slideIn45", "slideIn"]),
        (600., None, &|_| {}, ["slideIn62", "slideIn"]),
        (700., dock, &window(1112., 300.), ["slideIn79", "slideIn"]),
        (700., dock, &tree(1282.), ["slideIn45", "slideIn"]),
        (1168., dock, &tree(985.), ["slideOut86", "slideOut"]),
    ];
    for (x, dock, build, slides) in scenes {
        for (fps, scale) in RATES.into_iter().flat_map(|fps| [(fps, 1.), (fps, 0.58)]) {
            let mut s = Scene::new(fps, x, dock);
            s.plow = Plow::with_scale(scale);
            build(&mut s);
            s.cling();
            let name = format!("{} at {fps} fps, {scale}", slides[0]);
            let (mut tracks, mut followed, mut alone) = (vec![], 0, 0);
            let mut last = (s.parts(), s.claws()[1]);
            while s.step() == State::Climb {
                let track = s.g.cat.drawing.current_track().unwrap();
                if tracks.last() != Some(&track) {
                    tracks.push(track);
                }
                if let Some(gaze) = s.gaze() {
                    followed += 1;
                    if s.plow.sight().is_none() {
                        alone += 1;
                    } else if let Some(plow) = s.plow.bounds().filter(|_| followed > fps / 2) {
                        // Its eyes are on what shows of the plow, or just ahead of that.
                        let head = s.parts()[0][0];
                        let [rear, front] = [plow.x, plow.x + plow.width]
                            .map(|x| gaze - ((x - head) / 107.).atan());
                        assert!(rear > -0.1 && front < 0.35, "{name}: {rear:.2} {front:.2}");
                    }
                }
                let now = (s.parts(), s.claws()[1]);
                // It only hauls itself up again while it waits.
                let waits = track.starts_with("cling");
                assert!(waits || now.1 > last.1 - 0.01, "{name}: up again");
                for (now, then) in now.0.iter().zip(last.0) {
                    let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
                    assert!(moved < 160. / fps as f64 + 1.5, "{name}: {moved:.1} pt");
                }
                last = now;
            }
            assert_eq!(tracks[tracks.len() - 2..], slides, "{name}");
            let waited = 1000 * alone / fps;
            assert!((60..=500).contains(&waited), "{name}: waited {waited} ms");
        }
    }
}

#[test]
fn a_plow_that_never_comes_does_not_keep_it_up_there() {
    let hold = |s: &mut Scene, ms: usize| {
        s.cling();
        for _ in 0..ms * 60 / 1000 {
            s.step();
        }
    };
    let moments: [Act; 6] = [
        &|s| s.until(State::Alarm),
        &|s| s.until(State::Dash),
        &|s| s.until(State::Climb),
        &|s| hold(s, 200),
        &|s| hold(s, 900),
        &|s| hold(s, 2600),
    ];
    for (x, window, _) in WALLS {
        for (i, moment) in moments.iter().enumerate() {
            let mut s = Scene::new(60, x, Some(DOCK_RECT));
            s.window(window);
            s.start();
            moment(&mut s);
            s.plow.cancel();
            let mut last = s.parts();
            let mut states = vec![s.g.cat.state];
            for _ in 0..60 * 7 {
                let state = s.step();
                if states.last() != Some(&state) {
                    states.push(state);
                }
                let parts = s.parts();
                for (now, then) in parts.iter().zip(last) {
                    let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
                    assert!(moved < 21., "{i}: {state:?} moved {moved:.1} pt");
                }
                last = parts;
            }
            assert!(states.contains(&State::Alight), "{i}: {states:?}");
            assert!(!states.contains(&State::Land), "{i}: {states:?}");
            assert!(s.g.cat.flight.is_none());
        }
    }
}

#[test]
fn it_waits_for_a_plow_that_is_still_far_off() {
    for fps in [15, 60] {
        let mut s = Scene::new(fps, 1300., Some(LONG_DOCK));
        s.window(Rect::new(600., 300., 500., 590.));
        let mut last = s.parts();
        let mut tracks = vec![];
        s.start();
        while s.step() != State::Alight {
            let parts = s.parts();
            for (now, then) in parts.iter().zip(last) {
                let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
                assert!(moved < 780. / fps as f64 + 8., "{moved:.1} pt at {fps} fps");
            }
            last = parts;
            let track = s.g.cat.drawing.current_track().unwrap();
            if s.g.cat.state == State::Climb && tracks.last() != Some(&track) {
                tracks.push(track);
            }
        }
        assert_eq!(
            tracks,
            ["climb", "settleIn", "clingIn", "passOut", "slideOut"]
        );
    }
}

#[test]
fn a_second_plow_sends_it_back_up() {
    for fps in [15, 60] {
        let mut s = Scene::new(fps, 600., None);
        s.cling();
        let top = s.claws()[1];
        while s.plow.running() {
            s.step();
        }
        s.start();
        let mut last = (None, 0, s.parts());
        let (mut back, mut watched) = (false, false);
        loop {
            let state = s.step();
            if !s.plow.running() {
                break;
            }
            assert_eq!((state, s.g.cat.stage), (State::Climb, Stage::Hold));
            let (pose, parts) = (s.g.cat.drawing.current_pose(), s.parts());
            let still = if pose == last.0 { last.1 + 1 } else { 0 };
            assert!(still < fps * 3 / 4, "stuck in {pose:?}");
            for (now, then) in parts.iter().zip(last.2) {
                let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
                assert!(moved < 120. / fps as f64 + 1., "{moved:.1} pt at {fps} fps");
            }
            last = (pose, still, parts);
            back |= pose.is_some_and(|(track, _)| track == "clingOut")
                && (s.claws()[1] - top).abs() < 6.;
            watched |= back && pose.is_some_and(|(track, at)| track == "passIn" && at > 0.5);
        }
        assert!(back && watched);
        s.until(State::Alight);
        s.until(State::Sit);
    }
}

#[test]
fn losing_the_edge_on_the_way_down_costs_no_jump() {
    for (x, window, _) in WALLS {
        let mut s = Scene::new(60, x, Some(DOCK_RECT));
        s.window(window);
        s.cling();
        while s.g.cat.stage == Stage::Hold {
            s.step();
        }
        for _ in 0..12 {
            s.step();
        }
        let last = s.parts();
        s.windows.clear();
        assert_eq!(s.step(), State::Land);
        let [head, _] = s.parts();
        assert!((head[0] - last[0][0]).hypot(head[1] - last[0][1]) < 21.);
        s.until(State::Stand);

        // Once it is in the air that makes no difference.
        let mut s = Scene::new(60, x, Some(DOCK_RECT));
        s.window(window);
        s.cling();
        s.until(State::Alight);
        for _ in 0..12 {
            s.step();
        }
        let x = s.parts()[0][0];
        s.windows[0].frame.x -= 600.;
        s.step();
        assert!(
            (s.parts()[0][0] - x).abs() < 25.,
            "{x} to {}",
            s.parts()[0][0]
        );
        s.windows.clear();
        while s.step() == State::Alight {}
        assert_eq!(s.g.cat.state, State::Stand);
        assert_eq!(s.g.cat.drawing.uniforms.anchor[1], 916.);
    }
}

#[test]
fn a_small_tree_will_do() {
    for scale in [0.68, 0.72, 0.8, 1.32] {
        let mut s = Scene::new(60, 700., None);
        s.tree([1282., 982.]);
        s.g.desk.set_tree_layout(scale, 0.);
        s.step();
        assert_eq!(pass(&mut s, 60)[..6], ESCAPE, "{scale}");
    }
}

#[test]
fn it_moves_with_its_edge_and_lets_go_when_that_disappears() {
    let window = Rect::new(900., 300., 500., 590.);
    for gone in [false, true] {
        let mut s = Scene::new(60, 600., Some(DOCK_RECT));
        s.window(window);
        s.cling();
        let [x, y] = s.g.cat.drawing.uniforms.anchor;
        s.window(Rect::new(
            window.x + 30.,
            window.y - 8.,
            window.width,
            window.height,
        ));
        s.step();
        assert_eq!(s.g.cat.state, State::Climb);
        let at = s.g.cat.drawing.uniforms.anchor;
        assert!((at[0] - x - 30.).abs() < 1.5 && (at[1] - y + 8.).abs() < 1.5);
        if gone {
            s.windows.clear();
        } else {
            // Another window over the edge takes it away as well.
            s.windows.insert(
                0,
                Window {
                    id: 6,
                    frame: Rect::new(860., 500., 300., 300.),
                    seen: 0.,
                },
            );
        }
        assert_eq!(s.step(), State::Land);
        while s.step() == State::Land {}
        assert_eq!(s.g.cat.drawing.uniforms.anchor[1], 916.);
    }

    let mut s = Scene::new(60, 700., Some(DOCK_RECT));
    s.tree([1282., 982.]);
    s.cling();
    s.g.desk.set_tree(false, true);
    assert_eq!(s.step(), State::Land);
}

#[test]
fn it_lets_go_when_the_edge_no_longer_reaches_it() {
    // The lower end of the window is pulled up past its paws.
    let mut s = Scene::new(60, 600., Some(DOCK_RECT));
    s.window(Rect::new(900., 300., 500., 590.));
    s.cling();
    s.windows[0].frame.height = 400.;
    assert_eq!(s.step(), State::Land);

    // A window can become a floating panel without changing its id or frame.
    let mut s = Scene::new(60, 600., Some(DOCK_RECT));
    s.window(Rect::new(900., 300., 500., 590.));
    s.cling();
    s.no_perch(&[5]);
    assert_eq!(s.step(), State::Land);

    // The edge continues on the screen above this one.
    let mut s = Scene::new(60, 600., Some(DOCK_RECT));
    s.window(Rect::new(900., 300., 500., 590.));
    s.cling();
    s.windows[0].frame.y = -550.;
    assert_eq!(s.step(), State::Land);

    // The window is dragged down behind the bottom of the screen.
    let mut s = Scene::new(60, 600., None);
    s.window(Rect::new(900., 300., 500., 640.));
    s.cling();
    s.windows[0].frame.y += 40.;
    assert_eq!(s.step(), State::Climb);
    s.windows[0].frame.y += 160.;
    assert_eq!(s.step(), State::Land);

    // It moves out with the branches of a tree that grows, and loses one that shrinks.
    let mut s = Scene::new(60, 700., Some(DOCK_RECT));
    s.tree([1282., 982.]);
    s.cling();
    let [x, y] = s.g.cat.drawing.uniforms.anchor;
    s.g.desk.set_tree_layout(1.1, 0.);
    assert_eq!(s.step(), State::Climb);
    let at = s.g.cat.drawing.uniforms.anchor;
    assert!((at[0] - x + 5.7).abs() < 1.5 && (at[1] - y).abs() < 1.5);
    s.g.desk.set_tree_layout(0.6, 0.);
    assert_eq!(s.step(), State::Land);
}

#[test]
fn a_dock_that_grows_on_the_way_to_its_end_stops_the_run() {
    for dived in [false, true] {
        let mut s = Scene::new(60, 700., Some(SHORT_DOCK));
        s.tree([1282.6, 982.]);
        s.start();
        s.until(State::Dash);
        while dived && s.g.cat.drawing.uniforms.anchor[1] < 930. {
            s.step();
        }
        let last = s.parts();
        let Rect { x, width, .. } = SHORT_DOCK;
        s.g.snow.set_dock(Some(Rect {
            x: x - 26.,
            width: width + 52.,
            ..SHORT_DOCK
        }));
        assert_eq!(s.step(), if dived { State::Dash } else { State::Land });
        for (now, then) in s.parts().iter().zip(last) {
            let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
            assert!(moved < 21., "{moved:.1} pt: {then:?} -> {now:?}");
        }
    }
}

#[test]
fn a_dock_that_goes_away_before_the_leap_drops_the_cat() {
    // In every frame up to the leap, from a run and from standing.
    for x in [600., 830.] {
        for fps in [30, 60] {
            for frames in 0.. {
                let mut s = Scene::new(fps, x, Some(DOCK_RECT));
                s.window(Rect::new(900., 300., 500., 590.));
                s.start();
                s.until(State::Alarm);
                for _ in 0..frames {
                    s.step();
                }
                if s.g.cat.state == State::Leap {
                    break;
                }
                let last = s.parts();
                s.g.snow.set_dock(None);
                assert_eq!(
                    s.step(),
                    State::Land,
                    "{frames} frames from {x} at {fps} fps"
                );
                for (now, then) in s.parts().iter().zip(last) {
                    let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
                    assert!(moved < 21., "{moved:.1} pt: {then:?} -> {now:?}");
                }
            }
        }
    }
}

#[test]
fn a_dock_that_goes_away_under_the_leap_does_not_shift_it() {
    let mut s = Scene::new(60, 600., Some(DOCK_RECT));
    s.window(Rect::new(900., 300., 500., 590.));
    s.start();
    s.until(State::Leap);
    s.step();
    s.g.snow.set_dock(None);
    let mut last = s.parts();
    while s.step() != State::Climb {
        let parts = s.parts();
        for (now, then) in parts.iter().zip(last) {
            let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
            assert!(moved < 21., "{moved:.1} pt: {then:?} -> {now:?}");
        }
        last = parts;
    }
}

#[test]
fn without_time_or_a_way_up_it_flinches_and_stays() {
    let flinch = [State::Sit, State::Startled];
    // Nothing to climb beside this Dock.
    let mut s = Scene::new(60, 700., Some(LONG_DOCK));
    s.cover_side();
    assert_eq!(pass_through(&mut s), flinch);
    // The window hangs too high.
    let mut s = Scene::new(60, 600., Some(LONG_DOCK));
    s.window(Rect::new(900., 100., 500., 500.));
    s.cover_side();
    assert_eq!(pass_through(&mut s), flinch);
    // Another window covers its side.
    let mut s = Scene::new(60, 600., Some(LONG_DOCK));
    s.window(Rect::new(900., 300., 500., 590.));
    s.windows.insert(
        0,
        Window {
            id: 6,
            frame: Rect::new(700., 200., 400., 600.),
            seen: 0.,
        },
    );
    s.cover_side();
    assert_eq!(pass_through(&mut s), flinch);
    // A panel floats across its side, and is nothing to climb itself.
    for (panels, states) in [(&[9, 6][..], flinch), (&[9], [State::Sit, State::Alarm])] {
        let mut s = Scene::new(60, 600., Some(LONG_DOCK));
        s.window(Rect::new(900., 300., 500., 590.));
        s.windows.insert(
            0,
            Window {
                id: 6,
                frame: Rect::new(870., 420., 300., 460.),
                seen: 0.,
            },
        );
        s.cover_side();
        s.no_perch(panels);
        assert_eq!(pass_through(&mut s), states);
    }
    // Behind the windows this one would hide the cat on the tree.
    let mut s = Scene::new(60, 700., Some(LONG_DOCK));
    s.tree([1282., 982.]);
    s.layer = ObjectLayer::Behind;
    s.window(Rect::new(1180., 300., 300., 530.));
    assert_eq!(pass_through(&mut s), flinch);
    // The plow is right beside it by the time it looks up.
    let mut s = Scene::new(60, 200., None);
    s.start();
    s.plow.step(0.9, SCREEN, None, false, false);
    assert_eq!(pass_through(&mut s), flinch);
}

/// A taskbar as wide as the screen.
const TASKBAR: Rect = Rect::new(0., 934., SCREEN[0], 48.);

#[test]
fn it_gets_away_from_right_where_the_plow_comes_in() {
    let sleepy = || CatTiming {
        sit_to_loaf: [100; 2],
        loaf_to_lie_down: [100; 2],
        ..CatTiming::default()
    };
    for (lane, left) in [(Some(DOCK_RECT), 340.), (Some(TASKBAR), 0.), (None, 0.)] {
        for (i, fps) in (0..8).zip(RATES.into_iter().cycle()) {
            let x = left + 48. + 21. * f64::from(i);
            let mut s = Scene::new(fps, x, lane);
            assert_eq!(pass(&mut s, fps)[..5], ESCAPE[..5], "{fps} fps from {x}");
        }
        for x in [48., 130.] {
            let mut s = Scene::facing(Facing::Right, 30, left + x, lane, sleepy);
            s.idle = Some(IdleSample {
                idle_ms: 30 * 60_000,
                stale: false,
            });
            s.until(State::Sleep);
            let states = pass(&mut s, 30);
            assert_eq!(states[0], State::Sleep);
            assert_eq!(states[1..5], ESCAPE[1..5], "from {x}, asleep");
        }
    }
}

#[test]
fn from_the_foot_of_an_edge_it_leaps_right_up() {
    // Beside the tree and under it, where there is nowhere to run on so long a Dock.
    for (x, fps) in (1060..=1340).step_by(28).zip(RATES.into_iter().cycle()) {
        let side = if x <= 1200 {
            Facing::Right
        } else {
            Facing::Left
        };
        let x = f64::from(x);
        let mut s = Scene::facing(side, fps, x, Some(LONG_DOCK), CatTiming::default);
        s.tree([1200., 916.]);
        assert_eq!(pass(&mut s, fps)[..5], UP, "{fps} fps from {x}");
        assert_eq!(s.g.cat.drawing.uniforms.anchor[1], 916.);
    }
    // And at the end of the floor.
    for (x, fps) in (1396..=1464).step_by(17).zip(RATES.into_iter().cycle()) {
        let mut s = Scene::new(fps, f64::from(x), None);
        assert_eq!(pass(&mut s, fps)[..5], UP, "{fps} fps from {x}");
    }
}

/// The first two states of a cat that stays on the lane.
fn pass_through(s: &mut Scene) -> [State; 2] {
    let first = s.g.cat.state;
    s.start();
    while s.g.cat.state == first {
        s.step();
    }
    [first, s.g.cat.state]
}

#[test]
fn a_hand_can_take_it_off_the_edge_but_not_out_of_the_run() {
    let mut s = Scene::new(60, 700., Some(DOCK_RECT));
    s.tree([1282., 982.]);
    s.start();
    let target = |s: &Scene| {
        let cat = &s.g.cat;
        cat.hit_target(&s.g.snow, &[], &Visit::default(), &s.plow, None)
    };
    while (s.g.cat.state, s.g.cat.stage) != (State::Climb, Stage::Hold) {
        let state = s.step();
        let there = state == State::Sit || state == State::Climb && s.g.cat.stage == Stage::Hold;
        assert_eq!(target(&s).is_some(), there, "{state:?}");
    }
    let target = target(&s).unwrap();
    let space = s.g.cat.space();
    let around = |from: f64, size: f64| (-60..size as i32 + 60).map(move |d| from + f64::from(d));
    let fur: Vec<_> = around(space.x, space.width)
        .flat_map(|x| around(space.y, space.height).map(move |y| [x, y]))
        .filter(|&at| target.hit_rect(at).is_some())
        .collect();
    assert!(fur.len() > 500, "{} points on the fur", fur.len());
    // The hosts only ask for the target while the pointer is near.
    for at in fur {
        s.g.snow.set_pointer(0., at);
        assert!(s.g.cat.pointer_near(&s.g.snow), "{at:?}");
    }
    let [head, ..] = testing::parts(&s.g.cat, &target);
    s.g.snow.set_pointer(0., head);
    assert!(s.g.cat.pointer_near(&s.g.snow));
    assert!((head[0] - s.parts()[0][0]).hypot(head[1] - s.parts()[0][1]) < 1.);
    assert!(target.hit_rect(head).is_some());
    s.g.desk.set_cat(Some(target));
    let now = s.g.cat.elapsed_ms / 1000.;
    assert!(s.g.desk.grab(head, now));
    assert_eq!(s.step(), State::Climb);
    s.g.desk.drag([head[0] - 60., head[1] - 40.], now + 0.05);
    assert_eq!(s.step(), State::Carried);
    assert!(s.g.cat.flight.is_none());
    s.g.desk.release(now + 0.1);
    s.until(State::Land);
    s.until(State::Stand);
}

#[test]
fn an_edge_lost_on_the_way_ends_the_run_on_the_lane() {
    for state in [State::Alarm, State::Dash, State::Leap] {
        for lane in [Some(DOCK_RECT), None] {
            let y = lane.map_or(982., |d| d.y);
            let mut s = Scene::new(60, 700., lane);
            s.window(Rect::new(1100., y - 616., 300., 600.));
            s.start();
            s.until(state);
            for _ in 0..8 {
                s.step();
            }
            assert_eq!(s.g.cat.state, state);
            let x = s.g.cat.drawing.uniforms.anchor[0];
            s.windows.clear();
            assert_eq!(s.step(), State::Land);
            assert!((s.g.cat.drawing.uniforms.anchor[0] - x).abs() < 12.);
            while s.step() == State::Land {}
            assert_eq!(s.g.cat.drawing.uniforms.anchor[1], y as f32);
        }
    }
}

/// Lets the plow run out and counts the frames in which it drove through the cat's body.
fn run_over(s: &mut Scene) -> (usize, Vec<State>) {
    let (mut hits, mut states) = (0, vec![]);
    while s.plow.running() {
        let state = s.step();
        if states.last() != Some(&state) {
            states.push(state);
        }
        let [_, body] = s.parts();
        hits += usize::from(s.plow.bounds().is_some_and(|plow| plow.contains(body)));
    }
    (hits, states)
}

#[test]
fn a_cat_that_lost_its_edge_still_minds_the_plow() {
    let lost = |dock, state, other: Option<Rect>| {
        let mut s = Scene::new(60, 700., Some(dock));
        s.window(Rect::new(900., 300., 400., 590.));
        s.start();
        s.until(state);
        s.windows.clear();
        if let Some(frame) = other {
            s.window(frame);
            s.windows[0].id = 6;
        } else {
            s.cover_side();
        }
        run_over(&mut s)
    };
    // Nowhere else to go: it flinches like any cat in the way.
    for state in [State::Alarm, State::Dash, State::Climb] {
        let (_, states) = lost(LONG_DOCK, state, None);
        assert!(states.contains(&State::Startled), "{state:?}: {states:?}");
    }
    // Another edge still in reach: it runs for that one.
    for state in [State::Alarm, State::Dash] {
        let other = Rect::new(1120., 300., 380., 590.);
        let (hits, states) = lost(DOCK_RECT, state, Some(other));
        assert!(states.ends_with(&ESCAPE[1..5]), "{state:?}: {states:?}");
        assert_eq!(hits, 0, "{state:?}");
    }
}

#[test]
fn it_gets_away_from_whatever_it_was_doing() {
    let timing = || CatTiming {
        sit_to_loaf: [2000, 9000],
        loaf_to_lie_down: [500, 2000],
        sleep_to_wake: [1000, 2000],
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::desktop()
    };
    let window = Rect::new(1240., 300., 260., 600.);
    let mut from = std::collections::BTreeSet::new();
    let mut tracks = std::collections::BTreeSet::new();
    for seed in 0..24 {
        let fps = [15, 30, 60][seed % 3];
        let dock = Rect::new(200., 916., 1112., 66.);
        let side = if seed % 4 == 3 {
            Facing::Left
        } else {
            Facing::Right
        };
        let mut s = Scene::facing(side, fps, 420. + 24. * seed as f64, Some(dock), timing);
        s.idle = Some(IdleSample {
            idle_ms: 60_000,
            stale: false,
        });
        if seed % 2 == 0 {
            s.tree([1300., 982.]);
        } else {
            s.window(window);
        }
        for _ in 0..(seed * 53 % 300) * fps / 10 {
            s.step();
        }
        let before = s.g.cat.state;
        s.start();
        // Every third cat loses its edge, every third is taken away by a hand.
        let cut = (1. + (seed * 37 % 100) as f64 / 14.) * fps as f64;
        let mut last = s.parts();
        let mut fled = false;
        let mut held = false;
        for i in 0..16 * fps {
            let now = s.g.cat.elapsed_ms / 1000.;
            let mut taken = false;
            if i == cut as usize && seed % 3 == 1 {
                s.windows.clear();
                s.g.desk.set_tree(false, true);
            } else if i == cut as usize && seed % 3 == 2 {
                let target =
                    s.g.cat
                        .hit_target(&s.g.snow, &[], &Visit::default(), &s.plow, None);
                if let Some(target) = target {
                    let [_, at, _] = testing::parts(&s.g.cat, &target);
                    s.g.desk.set_cat(Some(target));
                    held = s.g.desk.grab(at, now);
                    if held {
                        s.g.desk.drag([at[0] - 30., at[1] - 30.], now + 0.01);
                        taken = true;
                    }
                }
            } else if held && i == cut as usize + fps {
                s.g.desk.release(now);
                held = false;
            }
            let state = s.step();
            if state == State::Alarm && !fled {
                fled = true;
                from.insert(format!("{before:?}"));
            }
            if fled && let Some(pose) = s.g.cat.drawing.current_track() {
                tracks.insert(pose);
            }
            let parts = s.parts();
            for (now, then) in parts.iter().zip(last) {
                let moved = (now[0] - then[0]).hypot(now[1] - then[1]);
                assert!(
                    taken || moved < 780. / fps as f64 + 8.,
                    "seed {seed}: {state:?} moved {moved:.1} pt at {fps} fps: {then:?} -> {now:?}"
                );
            }
            last = parts;
        }
        assert!(!s.plow.running() && s.g.cat.flight.is_none(), "seed {seed}");
        // Some of them jump down to the floor.
        let y = s.g.cat.drawing.uniforms.anchor[1];
        assert!(y == 916. || y == 982., "seed {seed}: {y}");
    }
    for state in ["Sit", "Walk", "Sleep"] {
        assert!(from.contains(state), "{from:?}");
    }
    for track in [
        "alarm",
        "alarmStand",
        "jolt",
        "perk",
        "spin",
        "spinOut",
        "bolt",
        "dash",
        "leap",
        "climb",
        "settleOut",
        "passIn",
        "slideIn",
        "alight",
        "alightOut",
        "reachDash",
        "reachWall",
    ] {
        assert!(tracks.contains(track), "never played {track}");
    }
}
