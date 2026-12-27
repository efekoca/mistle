use super::*;
use crate::geometry::tests::{candidate, monitor};
use crate::geometry::{Monitor, PixelRect, SnapshotState, WS_MAXIMIZE, WindowCandidate};
use crate::objects::{HitKind, hit_area_to_pixel_rect, hover_due};
use effects_core::cat::{CatTiming, IdleSample, State};
use effects_core::objects::{Desk, HitArea};
use effects_core::screens::Snapshot;
use effects_core::{DENSITIES, ObjectLayer, Rect};
use effects_render::{DOCK, cat::Play};

struct Desktop {
    monitor: Monitor,
    tracker: SnapshotState,
    local: Snapshot,
    layer: ObjectLayer,
    resident: Resident,
    snow: Snow,
    desk: Desk,
}

impl Desktop {
    fn new(layer: ObjectLayer, hz: usize) -> Option<Self> {
        let frame = PixelRect::new(-864, 90, 0, 576);
        let monitor = monitor(2, frame, frame, 1.5);
        let snow = Snow::new(576., 324., DENSITIES[0].1, hz as f32);
        let timing = CatTiming {
            stroll_percent: 100,
            walk_stroll: [16_000; 2],
            ..Default::default()
        };
        let mut cat = Cat::new(17, &snow, timing);
        cat.set_frames(Some(ginger()?));
        let mut game = Self {
            monitor,
            tracker: SnapshotState::default(),
            local: Snapshot::default(),
            layer,
            resident: Resident::new(CatCoat::Ginger, cat),
            snow,
            desk: Desk::new(576., 324., &[]),
        };
        game.tick(false);
        Some(game)
    }

    fn windows(&mut self, windows: &[WindowCandidate]) {
        self.tracker
            .apply_full(windows, 42, self.snow.params().time.into(), None);
    }

    fn tick(&mut self, idle: bool) -> State {
        let snapshot = self.tracker.snapshot();
        snapshot.project(&self.monitor, &mut self.local);
        for &id in &self.local.minimised {
            self.snow.spill(id);
        }
        let cat = &mut self.resident.cat;
        cat.limit_window_perches(self.monitor.perch_area(), &snapshot.no_perch);
        self.snow.set_panels(&self.local.panels);
        self.snow.step_objects_with_cat(
            &mut self.desk,
            self.layer,
            &self.local.windows,
            self.snow.params().time.into(),
            Some(0),
            Some(Play {
                cat,
                idle: idle.then_some(IdleSample {
                    idle_ms: 40_000,
                    stale: false,
                }),
                visit: &Visit::default(),
                plow: &Plow::default(),
            }),
        );
        self.snow.track(self.local.trail.make_contiguous());
        self.snow.step(&self.local.windows, &self.local.held);
        cat.sync_window_surface(&self.snow);
        cat.state()
    }

    fn drop_on_window(&mut self) -> WindowCandidate {
        let window = candidate(7, PixelRect::new(-738, 318, -198, 528));
        let target = self
            .resident
            .cat
            .hit_target(&self.snow, &[], &Visit::default(), &Plow::default(), None)
            .unwrap();
        let [x, y] = [target.anchor[0] + 9., target.anchor[1] - 27.];
        self.desk.set_cat(Some(target));
        assert!(self.desk.grab([x, y], 0.));
        self.desk.drag(
            [x + 224. - target.anchor[0], y + 152. - target.anchor[1]],
            0.1,
        );
        self.desk.release(0.1);
        self.windows(std::slice::from_ref(&window));
        assert_eq!(self.tick(false), State::Land);
        assert_eq!(
            self.resident
                .cat
                .bed_frame(self.snow.params(), self.snow.frame())
                .upper_slot(),
            1
        );
        for _ in 0..180 {
            if self.tick(false) == State::Stand {
                assert_eq!(self.resident.cat.drawing.uniforms.anchor, [224., 152.]);
                return window;
            }
        }
        panic!("did not land on the window");
    }

    fn hover(&mut self, anchor: [f64; 2]) -> HitArea {
        self.snow.set_pointer(4., [anchor[0], anchor[1] - 16.]);
        let target = self
            .resident
            .hit_target(
                &self.snow,
                &self.local.windows,
                &Visit::default(),
                &Plow::default(),
                None,
            )
            .unwrap();
        assert_eq!(target.anchor, anchor);
        let head = [anchor[0] + 9., anchor[1] - 27.];
        self.desk.set_cat(Some(target));
        let area = self
            .snow
            .params()
            .desktop_hover(
                &self.desk,
                head,
                &self.local.windows,
                self.snow.dock(),
                self.layer,
            )
            .unwrap();
        assert_eq!(area.kind, HitKind::Cat);
        let (x, y) = self.monitor.local_point_to_pixel(head);
        assert!(
            hit_area_to_pixel_rect(&self.monitor, area.rect)
                .unwrap()
                .contains_point(x, y)
        );
        area
    }
}

#[test]
fn dragging_then_closing_preserves_the_hit_target_through_the_fade() {
    for (hz, layer) in [
        (15, ObjectLayer::Behind),
        (30, ObjectLayer::Moving),
        (60, ObjectLayer::Front),
    ] {
        let Some(mut game) = Desktop::new(layer, hz) else {
            return;
        };
        let mut window = game.drop_on_window();
        let before = game.hover([224., 152.]);
        for i in 0..hz / 5 {
            window.frame.left += 24;
            window.frame.right += 24;
            assert!(
                game.tracker
                    .apply_single(&window, 42, 2. + i as f64 / hz as f64)
            );
            game.tick(false);
        }
        let x = 224. + (hz / 5) as f64 * 16.;
        let after = game.hover([x, 152.]);
        assert!(hover_due(Some((before, 3.)), Some(after), 3.1, 0.));
        assert_eq!(game.snow.params().fade, 1.);
        game.windows(&[]);
        assert_eq!(game.tick(false), State::Land);
        assert_eq!(game.snow.params().fade, 1.);
        for _ in 0..hz / 15 {
            game.tick(false);
        }
        let y = game.resident.cat.drawing.uniforms.anchor[1];
        let area = game.hover([x, y.into()]);
        assert!(effects_render::faded_at(
            game.snow.params(),
            [x, area.rect.y + area.rect.height * 0.5]
        ));
        for _ in 0..hz * 2 {
            game.tick(false);
        }
        assert_eq!(game.resident.cat.drawing.uniforms.anchor[1], 324.);
        assert_eq!(game.snow.params().fade, 0.);
    }
}

#[test]
fn window_snow_lifts_the_target_and_resize_preserves_the_paw_position() {
    let Some(mut game) = Desktop::new(ObjectLayer::Moving, 30) else {
        return;
    };
    let mut window = game.drop_on_window();
    let cat = &mut game.resident.cat;
    let frame = cat.bed_frame(game.snow.params(), game.snow.frame());
    assert_eq!(bed_copy_boxes(frame)[1], (4096, 8192, 4096));
    cat.set_bed(&[[0; COLS], [2560; COLS]], frame);
    game.hover([224., 145.]);
    window.frame.left += 60;
    window.frame.top -= 30;
    game.windows(&[window]);
    game.tick(false);
    game.hover([224., 132.]);
    let mut walked = false;
    let mut turned = false;
    for _ in 0..600 {
        let state = game.tick(true);
        walked |= state == State::Walk;
        turned |= state == State::Turn;
        let [x, y] = game.resident.cat.drawing.uniforms.anchor;
        assert!((172. ..=396.).contains(&x));
        assert_eq!(y, 132.);
    }
    assert!(walked && turned);
}

#[test]
fn minimising_cloaking_or_covering_the_edge_drops_the_cat() {
    for cause in [
        "minimise",
        "cloak",
        "cover",
        "unconfirmed",
        "maximise",
        "offscreen",
        "unknown DPI",
    ] {
        let Some(mut game) = Desktop::new(ObjectLayer::Front, 30) else {
            return;
        };
        let mut w = game.drop_on_window();
        game.snow.set_dock(Some(Rect::new(0., 296., 576., 28.)));
        let mut windows = Vec::new();
        match cause {
            "minimise" => w.iconic = true,
            "cloak" => w.cloaked = true,
            "unconfirmed" => w.dwm_confirmed = false,
            "maximise" => w.style = WS_MAXIMIZE,
            "offscreen" => w.frame = PixelRect::new(0, 318, 540, 528),
            "unknown DPI" => game.monitor.dpi_confirmed = false,
            "cover" => {
                let cover = candidate(8, PixelRect::new(-620, 210, -330, 450));
                game.windows(&[w.clone(), cover.clone()]);
                assert_ne!(game.tick(false), State::Land);
                windows.push(cover);
            }
            _ => unreachable!(),
        }
        windows.push(w);
        game.windows(&windows);
        assert_eq!(game.tick(false), State::Land, "{cause}");
        for _ in 0..90 {
            game.tick(false);
        }
        assert_eq!(
            game.resident
                .cat
                .bed_frame(game.snow.params(), game.snow.frame())
                .upper_slot(),
            DOCK
        );
        assert_eq!(game.resident.cat.drawing.uniforms.anchor[1], 296.);
    }
}

#[test]
fn rebuilding_at_a_new_dpi_keeps_the_same_seat_on_the_window() {
    let Some(mut game) = Desktop::new(ObjectLayer::Moving, 30) else {
        return;
    };
    let window = game.drop_on_window();
    for (scale, anchor) in [(1., [336., 228.]), (1.5, [224., 152.])] {
        let kept = KeptResident {
            key: "secondary".into(),
            width: game.monitor.size_points()[0],
            resident: Box::new(game.resident),
        };
        game.monitor.scale = scale;
        let [w, h] = game.monitor.size_points();
        game.snow = Snow::new(w as f32, h as f32, DENSITIES[0].1, 30.);
        game.desk = Desk::new(w, h, &[]);
        let mut kept = Some(kept);
        assert!(KeptResident::take_for(&mut kept, "primary", w).is_none());
        game.resident = *KeptResident::take_for(&mut kept, "secondary", w).unwrap();
        assert!(kept.is_none());
        game.windows(std::slice::from_ref(&window));
        assert_eq!(game.tick(false), State::Stand);
        game.hover(anchor);
        assert_eq!(
            game.resident
                .cat
                .bed_frame(game.snow.params(), game.snow.frame())
                .upper_slot(),
            1
        );
    }
}
