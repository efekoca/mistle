//! Hesper's time with the cat, in authored seconds within a visit.

use super::{Host, SCALE, gap};
use crate::visitor::petting::{Petting, STROKES, TOUCH, stepped};
use crate::visitor::{BREATH_PERIOD, Motion};

/// How long Hesper has stood there before turning to the cat.
pub(super) const LOOKED: f64 = 0.3;
/// How long Hesper waits for a cat that is still getting ready: a whole breath.
const PATIENCE: f64 = BREATH_PERIOD as f64;
/// How long it takes Hesper to turn around when the cat leaves.
const TURN: f64 = 0.2;
/// The cat closes its eyes this long before the hand is there.
const FORESEEN: f64 = 0.15;
/// Hesper holds its breath within this time.
const CALM: f64 = 0.3;
/// How far the top of the head of a cat in its seat may be off.
const OFF: [f64; 2] = [6., 9.];

/// Where it is expected.
fn crown(size: f64) -> [f64; 2] {
    [(gap(size) - 8.5 * size) / SCALE, -39. * size]
}

#[derive(Debug, Default)]
pub(super) struct Meeting {
    waited: f64,
    /// The way to the cat's head, then the strokes, then the same way back.
    approach: f64,
    stroke: f64,
    /// From 1 on the way there to -1 on the way back.
    pace: f64,
    /// Since the cat was ready.
    since: f64,
    crown: Option<[f64; 2]>,
    size: f64,
    ground: f64,
    leaving: bool,
    over: bool,
}

impl Meeting {
    /// Takes the cat in art units from the ground anchor. Returns the time left over at the end.
    pub fn step(&mut self, dt: f64, cat: Option<Host>) -> f64 {
        let near = |cat: Host| {
            let (at, there) = (cat.crown?, crown(cat.size));
            let near = (0..2).all(|i| (at[i] - there[i]).abs() <= OFF[i] * cat.size);
            near.then_some(at)
        };
        let crown = cat.and_then(near);
        if !self.began() && crown.is_none() {
            let wait = cat.map_or(0., |_| PATIENCE - self.waited);
            self.over = dt >= wait;
            self.waited += dt.min(wait);
            return (dt - wait).max(0.);
        }
        self.size = cat.map_or(self.size, |cat| cat.size);
        self.since += dt;
        self.ground = cat.and_then(|cat| cat.ground).unwrap_or(self.ground);
        self.leaving |= crown.is_none() || self.stroke >= f64::from(STROKES);
        if let Some(crown) = crown.filter(|_| !self.leaving) {
            let at = self.crown.get_or_insert(crown);
            let t = 1. - (-dt / 0.1).exp();
            *at = std::array::from_fn(|i| at[i] + (crown[i] - at[i]) * t);
        }
        if !self.leaving && self.approach == f64::from(TOUCH) {
            self.pace = 0.;
            self.stroke = (self.stroke + dt).min(STROKES.into());
            return 0.;
        }
        let pace = self.pace;
        self.pace = if self.leaving {
            (pace - dt / TURN).max(-1.)
        } else {
            1.
        };
        self.approach += if self.leaving {
            0.5 * (pace + self.pace) * dt
        } else {
            dt
        };
        let beyond = self.approach - f64::from(TOUCH);
        if beyond > 0. {
            self.approach = TOUCH.into();
            if !self.leaving {
                self.stroke = beyond;
            }
        }
        self.over = self.leaving && self.approach <= 0.;
        if self.over { -self.approach } else { 0. }
    }

    pub fn began(&self) -> bool {
        self.crown.is_some()
    }

    pub fn over(&self) -> bool {
        self.over
    }

    /// The hand is on the cat's head, or almost.
    pub fn strokes(&self) -> bool {
        !self.leaving && self.approach >= f64::from(TOUCH) - FORESEEN
    }

    /// How many steps Hesper stands ahead of the greeting.
    pub fn stepped(&self) -> f64 {
        stepped(self.approach as f32).into()
    }

    pub fn motion(&self) -> Motion {
        let seconds = LOOKED + self.waited;
        match self.crown {
            Some(crown) => Motion::Pet(Petting {
                approach: self.approach as f32,
                stroke: self.stroke as f32,
                crown: crown.map(|v| v as f32),
                size: self.size as f32,
                ground: self.ground as f32,
                breath: (seconds * (1. - self.since / CALM).max(0.)) as f32,
            }),
            None => Motion::Stand {
                seconds: seconds as f32,
                blink: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    const SIZE: [f64; 2] = [1000., 300.];
    const DOCK: Option<Rect> = Some(Rect::new(60., 240., 880., 60.));

    /// A cat that sits at `seat`, and is ready for Hesper or not yet.
    fn cat(visit: &Visit, seat: f64, ready: bool) -> Option<Host> {
        let floor = visit.0.as_ref()?.track.lane.y;
        Some(Host {
            size: 1.,
            seat,
            crown: ready.then_some([seat - 8.5, floor - 36.]),
            ground: Some(0.),
        })
    }

    fn plan(dock: Option<Rect>, seat: Option<f64>) -> Plan {
        let floor = dock.map_or(SIZE[1], |d| d.y);
        let space = Rect::new(seat.unwrap_or(500.) - 48., floor - 52., 96., 52.);
        Plan::new(SIZE, dock, &[], None, Arrival::Invited)
            .unwrap()
            .meet(
                CatPlace {
                    size: 1.,
                    space,
                    seat,
                },
                &[],
                dock,
            )
    }

    #[derive(Debug, Default)]
    struct Story {
        /// How long Hesper stood still and how long the hand was on the cat.
        stood: f64,
        stroked: f64,
        stop: f32,
        prints: Vec<f32>,
        approach: Vec<f32>,
        smiled: bool,
    }

    fn play(
        mut visit: Visit,
        dock: Option<Rect>,
        fps: usize,
        reduced: bool,
        mut cat: impl FnMut(&Visit, f64) -> Option<Host>,
    ) -> Story {
        let dt = 1. / fps as f64;
        let mut story = Story::default();
        let mut last = f32::MIN;
        for i in 0.. {
            assert!(i < 90 * fps);
            visit.welcome(cat(&visit, i as f64 * dt), &[], dock);
            let frame = visit.step(dt, SIZE, dock, reduced);
            // The star path outlasts Hesper.
            let Some(frame) = frame else {
                if visit.running() {
                    continue;
                }
                break;
            };
            let x = frame.anchor[0];
            assert!(x >= last, "{x} {last}");
            if x == last {
                story.stood += dt;
                story.stop = x;
                story.approach.extend(frame.footprint);
            }
            last = x;
            if visit.strokes() {
                story.stroked += dt;
            }
            story.smiled |= frame.pose.behind().is_some();
            story.prints.extend(frame.footprint);
        }
        story
    }

    #[test]
    fn hesper_strokes_the_cat_from_the_same_place_at_every_speed() {
        for (dock, seat) in [(None, 300.4), (None, 903.), (DOCK, 562.996)] {
            for (fps, reduced) in [(15, false), (30, false), (60, true), (144, false)] {
                let visit = plan(dock, Some(seat)).start();
                let story = play(visit, dock, fps, reduced, |v, _| cat(v, seat, true));
                let stretch = if reduced { 1.5 } else { 1. };
                let tick = 2.5 / fps as f64;
                assert_eq!(story.stop, (seat - GAP) as f32);
                assert!(story.smiled);
                let stroked = (f64::from(STROKES) + FORESEEN) * stretch;
                assert!((story.stroked - stroked).abs() < tick, "{story:?}");
                let way = 2. * f64::from(TOUCH) + TURN / 2. + f64::from(STROKES);
                let stood = (PAUSE - (SETTLE - LOOKED) + way) * stretch;
                assert!(
                    (story.stood - stood).abs() < tick,
                    "{fps} {reduced} {story:?}"
                );

                // Both steps leave prints. The walk goes on through them.
                let print = |step: f64| (seat - GAP + step * STEP) as f32;
                assert_eq!(story.approach, [print(1.5), print(2.5)]);
                assert!(
                    story
                        .prints
                        .windows(3)
                        .any(|p| p == [print(1.5), print(2.5), print(3.5)])
                );
                for pair in story.prints.windows(2) {
                    assert!((f64::from(pair[1] - pair[0]) - STEP).abs() < 0.001);
                }
            }
        }
    }

    #[test]
    fn hesper_waits_a_breath_for_a_cat_that_is_not_ready() {
        for reduced in [false, true] {
            let stretch = if reduced { 1.5 } else { 1. };
            for (there, wait) in [(true, PATIENCE), (false, 0.)] {
                let visit = plan(None, Some(500.)).start();
                let story = play(visit, None, 60, reduced, |v, _| {
                    cat(v, 500., false).filter(|_| there)
                });
                assert!(
                    (story.stood - (PAUSE + wait) * stretch).abs() < 0.05,
                    "{story:?}"
                );
                assert_eq!((story.stroked, story.smiled), (0., false));
            }
        }
    }

    #[test]
    fn a_cat_that_leaves_turns_hesper_around() {
        // On the way to it, before the first stroke, in the middle of one, and in the last.
        for (after, stroked) in [
            (0.2, false),
            (1.6, false),
            (2.4, false),
            (3., true),
            (3.5, true),
            (5.4, true),
        ] {
            let mut met = None;
            let visit = plan(DOCK, Some(500.)).start();
            let story = play(visit, DOCK, 60, false, |v, now| {
                let trip = v.0.as_ref()?;
                if trip.pause >= BLEND + LOOKED {
                    met.get_or_insert(now);
                }
                // Dropped where Hesper could walk on to it.
                let gone = met.is_some_and(|at| now > at + after);
                cat(v, if gone { 700. } else { 500. }, !gone)
            });
            assert_eq!(story.stop, (500. - GAP) as f32);
            assert_eq!(story.stroked > 0., stroked, "{after}");
            assert!(story.stood < PAUSE + 2. * after + 1., "{after} {story:?}");
        }
    }

    #[test]
    fn hesper_changes_step_for_a_cat_that_has_moved() {
        for (moved, seat) in [(720., 720.), (420., 420.), (260., 500.), (1010., 500.)] {
            let visit = plan(None, Some(500.)).start();
            let story = play(visit, None, 60, false, |v, now| {
                cat(v, if now < 7. { 500. } else { moved }, true)
            });
            assert_eq!(story.stop, (seat - GAP) as f32, "{moved}");
            assert_eq!(story.stroked > 0., seat == moved);
            for pair in story.prints.windows(2) {
                let step = f64::from(pair[1] - pair[0]) / STEP;
                assert!((0.8..1.2).contains(&step), "{moved} {step}");
            }
        }
    }

    #[test]
    fn hesper_needs_room_at_a_new_seat_too() {
        let mut visit = plan(None, Some(500.)).start();
        let window = Window {
            id: 1,
            frame: Rect::new(611., 230., 8., 70.),
            seen: 0.,
        };
        visit.welcome(cat(&visit, 720., true), &[window], None);
        visit.step(0.1, SIZE, None, false);
        assert_eq!(visit.0.as_ref().unwrap().stop, 500. - GAP);
        visit.welcome(cat(&visit, 720., true), &[], None);
        visit.step(0.1, SIZE, None, false);
        assert_eq!(visit.0.as_ref().unwrap().stop, 720. - GAP);
    }

    #[test]
    fn a_dock_that_loses_the_cats_place_only_turns_hesper_around() {
        let narrow = Some(Rect::new(80., 240., 840., 60.));
        for after in [0, 120, 240] {
            let mut visit = plan(DOCK, Some(930.)).start();
            let (mut last, mut met, mut stroked) = (f32::MIN, 0, 0);
            loop {
                let dock = if met > after { narrow } else { DOCK };
                visit.welcome(cat(&visit, 930., true), &[], dock);
                let Some(frame) = visit.step(1. / 60., SIZE, dock, false) else {
                    break;
                };
                met += usize::from(frame.anchor[0] == last);
                stroked += usize::from(visit.strokes());
                last = frame.anchor[0];
            }
            // Hesper goes on to the end of the lane, and no hand is left on the cat.
            assert!(f64::from(last) > 920. - FRONT, "{after} {last}");
            assert!(stroked <= after, "{after} {stroked}");
        }
    }

    #[test]
    fn the_gate_closes_behind_hesper_beside_a_cat_near_it() {
        // The cat goes to the end of the Dock while Hesper comes in there.
        let mut seat = 500.;
        let mut visit = plan(DOCK, Some(seat)).start();
        let mut gates = [0f32; 2];
        while visit.running() {
            visit.welcome(cat(&visit, seat, true), &[], DOCK);
            visit.step(1. / 60., SIZE, DOCK, false);
            let gate = visit.stage().map_or(0., |s| s.gates[0]);
            gates[0] = gates[0].max(gate);
            if gate > 0. {
                seat = 60. + BACK + GAP;
            }
            if visit.strokes() {
                gates[1] = gates[1].max(gate);
            }
        }
        assert_eq!(gates, [1., 0.]);
    }

    #[test]
    fn hesper_does_not_go_behind_a_dock_at_the_side_to_meet_the_cat() {
        let dock = Some(Rect::new(0., 30., 75., 560.));
        let clear = Plan::new([1000., 600.], dock, &[], None, Arrival::Invited).unwrap();
        let stop = clear.stop;
        let beside = |seat: f64| CatPlace {
            size: 1.,
            space: Rect::new(seat - 48., 548., 96., 52.),
            seat: Some(seat),
        };
        let plan = clear.meet(beside(130.), &[], dock);
        assert!(plan.destination != Destination::Cat && plan.stop == stop);
        let first = 75. + BACK + GAP;
        for (seat, met) in [(first - 1., false), (first + 1., true)] {
            let plan = Plan::new([1000., 600.], dock, &[], None, Arrival::Invited).unwrap();
            let plan = plan.meet(beside(seat), &[], dock);
            assert_eq!(plan.destination == Destination::Cat, met, "{seat}");
            // Nor does the cat draw Hesper there on the way.
            let visit = plan.start();
            visit.welcome(cat(&visit, seat, true), &[], dock);
            assert!(!met || visit.0.as_ref().unwrap().host.get().is_some());
            visit.welcome(cat(&visit, 130., true), &[], dock);
            assert!(visit.0.as_ref().unwrap().host.get().is_none());
        }
    }

    /// A 14-inch laptop whose Dock leaves room on both sides, and a window down to its top.
    const LAPTOP: [f64; 2] = [1512., 982.];
    const SHORT: Rect = Rect::new(335., 913., 842., 69.);

    fn zoomed(bottom: f64) -> [Window; 1] {
        [Window {
            id: 1,
            frame: Rect::new(0., 33., 1512., bottom - 33.),
            seen: 0.,
        }]
    }

    fn on_the_floor(seat: f64) -> CatPlace {
        CatPlace {
            size: 1.,
            space: Rect::new(seat - 48., 930., 96., 52.),
            seat: Some(seat),
        }
    }

    #[test]
    fn hesper_comes_to_a_cat_on_the_floor_beside_the_dock() {
        let dock = Some(SHORT);
        let desk = Desk::new(LAPTOP[0], LAPTOP[1], &[]);
        let end = SHORT.x + SHORT.width;
        for (seat, met) in [
            (110., false),
            (111., true),
            (256., true),
            (334., true),
            (end + 110., false),
            (end + 111., true),
            (1464., true),
        ] {
            for arrival in [Arrival::Invited, Arrival::Surprise { preferred: false }] {
                for (layer, bottom, room) in [
                    (ObjectLayer::Behind, SHORT.y, true),
                    (ObjectLayer::Behind, 940., false),
                    (ObjectLayer::Front, 940., true),
                ] {
                    let windows = zoomed(bottom);
                    let objects = Some((&desk, layer));
                    let plan = Plan::new(LAPTOP, dock, &windows, objects, arrival).unwrap();
                    let plan = plan.meet(on_the_floor(seat), &windows, dock);
                    assert_eq!(plan.destination == Destination::Cat, met && room, "{seat}");
                    if !(met && room) {
                        assert!(plan.lane.dock);
                        continue;
                    }
                    let ends = if seat < SHORT.x {
                        [0., SHORT.x]
                    } else {
                        [end, LAPTOP[0]]
                    };
                    let lane = plan.lane;
                    assert_eq!(([lane.left, lane.right], lane.y), (ends, LAPTOP[1]));
                    // A window that ends at the Dock is not in the way of a surprise there.
                    let surprise = matches!(arrival, Arrival::Surprise { .. });
                    assert_eq!(plan.covered, surprise && bottom > SHORT.y);
                    let visit = plan.start();
                    assert_eq!(visit.clear_path(LAPTOP, dock, &windows), bottom == SHORT.y);
                    for (x, dock, passed) in [
                        (seat, false, true),
                        (seat, true, false),
                        (LAPTOP[0] - seat, false, false),
                    ] {
                        assert_eq!(visit.passes(x, dock), passed, "{seat} {x}");
                    }
                }
            }
        }
    }

    #[test]
    fn beside_the_dock_a_visit_runs_its_whole_course() {
        for (seat, ends) in [(256., [0., 335.]), (1360., [1177., 1512.])] {
            // The Dock takes one more app, and goes away, while Hesper is there.
            for change in [None, Some(50.), Some(f64::INFINITY)] {
                let plan = Plan::new(LAPTOP, Some(SHORT), &[], None, Arrival::Invited).unwrap();
                let mut visit = plan.meet(on_the_floor(seat), &[], Some(SHORT)).start();
                let (mut strokes, mut gates, mut last, mut frames) = (0, [0_f32; 2], f32::MIN, 0);
                while visit.running() {
                    frames += 1;
                    assert!(frames < 60 * 60);
                    let dock = match change {
                        Some(more) if strokes > 0 => (more < 100.).then(|| {
                            let (x, width) = (SHORT.x - more / 2., SHORT.width + more);
                            Rect::new(x, SHORT.y, width, SHORT.height)
                        }),
                        _ => Some(SHORT),
                    };
                    visit.welcome(cat(&visit, seat, true), &[], dock);
                    let frame = visit.step(1. / 60., LAPTOP, dock, false);
                    strokes += usize::from(visit.strokes());
                    if let Some(stage) = visit.stage() {
                        gates = [0, 1].map(|i| gates[i].max(stage.gates[i]));
                        assert_eq!(stage.ground, 982.);
                    }
                    let Some(frame) = frame else { continue };
                    assert!(!frame.on_dock && frame.anchor[1] == 982.);
                    // Hesper starts whole strides before the lane and leaves right behind it.
                    let way = ends[0] - FRONT - 2. * CYCLE..ends[1] + 25. + BACK;
                    assert!(
                        way.contains(&f64::from(frame.anchor[0])),
                        "{:?}",
                        frame.anchor
                    );
                    assert!(strokes > 0 || frame.anchor[0] >= last);
                    last = frame.anchor[0];
                    let near = |a: f32, b: f64| (f64::from(a) - b).abs() <= 25.;
                    assert!(near(frame.clip[0], ends[0]) && near(frame.clip[1], ends[1]));
                }
                assert!(
                    strokes > 60 && gates == [1.; 2],
                    "{seat} {change:?} {strokes} {gates:?}"
                );
            }
        }
    }

    #[test]
    fn a_window_behind_the_cat_keeps_nobody_away() {
        // A 14-inch laptop with a browser down to the Dock.
        let size = [1512., 982.];
        let dock = Some(Rect::new(256., 915., 1000., 67.));
        let browser = [Window {
            id: 1,
            frame: Rect::new(0., 33., 1512., 882.),
            seen: 0.,
        }];
        let desk = Desk::new(size[0], size[1], &[]);
        let place = CatPlace {
            size: 1.,
            space: Rect::new(852., 863., 96., 52.),
            seat: Some(900.),
        };
        for (layer, met) in [
            (ObjectLayer::Behind, false),
            (ObjectLayer::Moving, false),
            (ObjectLayer::Front, true),
        ] {
            let objects = Some((&desk, layer));
            for arrival in [Arrival::Invited, Arrival::Surprise { preferred: false }] {
                let plan = Plan::new(size, dock, &browser, objects, arrival).unwrap();
                let plan = plan.meet(place, &browser, dock);
                assert_eq!(plan.destination == Destination::Cat, met, "{layer:?}");
            }
        }
    }

    #[test]
    fn the_cat_comes_first_as_long_as_there_is_room_for_hesper() {
        for (dock, seat) in [(None, 111.), (DOCK, 171.), (DOCK, 939.)] {
            let cat = plan(dock, Some(seat));
            assert!(cat.destination == Destination::Cat && cat.stop == seat - GAP);
            assert!(cat.priority() > plan(dock, None).priority());
        }
        for (dock, seat) in [(None, 110.), (DOCK, 170.), (DOCK, 941.)] {
            let away = plan(dock, Some(seat));
            assert!(away.destination != Destination::Cat);
            assert!(away.start().guest().is_none());
        }
        // Neither a cat below the Dock nor a place behind a window will do.
        let window = |x| Window {
            id: 1,
            frame: Rect::new(x, 0., 40., 240.),
            seen: 0.,
        };
        for (floor, x, met) in [
            (240., 0., true),
            (300., 0., false),
            (240., 290., true),
            (240., 300., false),
            (240., 380., false),
        ] {
            let space = Rect::new(400., floor - 52., 96., 52.);
            let seat = Some(448.);
            let windows = [window(x)];
            let plan = Plan::new(SIZE, DOCK, &windows, None, Arrival::Invited)
                .unwrap()
                .meet(
                    CatPlace {
                        size: 1.,
                        space,
                        seat,
                    },
                    &windows,
                    DOCK,
                );
            assert_eq!(plan.destination == Destination::Cat, met, "{floor} {x}");
        }
    }
}
