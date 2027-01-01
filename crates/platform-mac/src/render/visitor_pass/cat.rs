use super::*;
use effects_core::cat::{Beat, CatTiming, Facing, Frame as CatFrame, IdleSample, State};
use effects_core::{CatCoat, objects::CatTarget, plow::Plow};
use effects_render::cat::{Cat, testing};

mod desktop;
mod three;

const IDLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 30_000,
    stale: false,
});

fn frame(state: State, facing: Facing) -> CatFrame<'static> {
    CatFrame {
        state,
        stage: effects_core::cat::Stage::Clip,
        local_ms: 0.,
        facing,
        seated_turn: false,
        x: 288.,
        stride: 0.,
        root_scale: 1.,
        close: false,
        bursts: false,
        glance: 1.,
        travel: 0.,
        on_dock: false,
        boxed: None,
        reduced: false,
        beat: None,
        purr: None,
        events: &[],
        next_change_ms: None,
    }
}

#[test]
fn a_grasped_ball_follows_the_cat_through_layer_changes() {
    let mut stage = Stage::new([576, 324], 2, 30, None);
    let mut desk = Desk::new(576., 324., &[]);
    let timing = CatTiming {
        pounce_percent: 100,
        ..CatTiming::default()
    };
    desktop::any_resident(&stage, CatCoat::Ginger, timing);
    stage.step_cat(&mut desk, 0.);
    let x = stage
        .scene
        .with_cat(|cat| f64::from(cat.unwrap().drawing.uniforms().anchor[0]))
        + 66.;
    assert!(desk.add(x) && desk.grab([x, 316.], 0.));
    desk.drag([x + 10.5, 308.1], 0.1);
    desk.drag([x, 306.], 0.17);
    desk.release(0.17);
    for i in 0..60 {
        stage.step_cat(&mut desk, 0.17 + f64::from(i) / 30.);
        if desk.grasp_id().is_some() {
            break;
        }
    }
    assert_eq!(desk.grasp_index(), Some(0));
    stage.scene.with_cat(|cat| {
        let drawing = &cat.unwrap().drawing;
        assert!(drawing.preview_frame().is_some());
        assert!(drawing.ball_layer().is_some());
    });
    stage.draw(&[]);
    let clear = stage.target.front_pixels().1;
    let windows = [Window {
        id: 1,
        frame: Rect::new(0., 0., 576., 324.),
        seen: 0.,
    }];
    for layer in [ObjectLayer::Behind, ObjectLayer::Front, ObjectLayer::Moving] {
        stage.snow.set_desktop(&mut desk, layer);
        assert_eq!(stage.snow.params().foreground_balls & 1, 0);
        stage.draw_with_windows(&[], &windows);
        let pixels = stage.target.front_pixels().1;
        if layer == ObjectLayer::Front {
            assert!(pixels == clear);
        } else {
            assert!(pixels.iter().all(|&c| c == 0));
        }
    }

    stage.scene.refuse_ball_in_paws();
    stage.draw(&[]);
    let whole = stage.target.front_pixels().1;
    let snowy = |pixels: &[u8]| pixels.chunks_exact(4).filter(|p| p[0] > 200).count();
    let [before, after] = [&clear, &whole].map(|p| snowy(p));
    assert!(after.abs_diff(before) < before / 20, "{before} {after}");
}

#[test]
fn paused_ticker_with_a_cat_never_acquires_or_submits() {
    for scale in [1, 2, 3] {
        let mut stage = Stage::new([192, 144], scale, 30, None);
        desktop::any_resident(&stage, CatCoat::Ginger, CatTiming::desktop());
        stage.step_cat(&mut Desk::new(192., 144., &[]), 0.);
        stage.draw(&[]);
        let ticker = Ticker::new(stage.display(0, Windows::default()));
        let s = ticker.ivars();
        s.paused.store(true, Relaxed);
        for i in 0..60 {
            ticker.frame(i as f64);
        }
        assert_eq!(s.target.acquisitions.get(), 1);
        assert_eq!(s.scene.submissions.get(), 1);
        assert_eq!(s.last_commit.get(), 0.);
    }
}

#[test]
fn immediate_stop_freezes_the_cat_and_releases_a_grasped_ball() {
    let _profile = crate::hit::PROFILE.lock().unwrap();
    for concealed in [false, true] {
        let mut stage = Stage::new([576, 324], 2, 30, None);
        let timing = CatTiming {
            pounce_percent: 100,
            ..CatTiming::default()
        };
        desktop::any_resident(&stage, CatCoat::Ginger, timing);
        let key = "stop-freeze-test";
        let size = [576., 324.];
        crate::hit::desk(key, size, |desk, _, _, _| {
            desk.clear();
            stage.step_cat(desk, 0.);
            let x = stage
                .scene
                .with_cat(|cat| f64::from(cat.unwrap().drawing.uniforms().anchor[0]))
                + 66.;
            assert!(desk.add(x) && desk.grab([x, 316.], 0.));
            desk.drag([x + 10.5, 308.1], 0.1);
            desk.drag([x, 306.], 0.17);
            desk.release(0.17);
            for i in 0..60 {
                stage.step_cat(desk, 0.17 + f64::from(i) / 30.);
                if desk.grasp_id().is_some() {
                    break;
                }
            }
            assert!(desk.grasp_id().is_some());
        });
        assert!(stage.scene.with_cat(|cat| cat.unwrap().wants_bed()));

        let mut screen = stage.display(0, Windows::default());
        screen.key = Arc::from(key);
        screen.stop(concealed);

        assert!(!screen.scene.with_cat(|cat| cat.unwrap().wants_bed()));
        crate::hit::desk(key, size, |desk, _, _, _| {
            assert!(
                desk.grasp_id().is_none(),
                "stop(concealed={concealed}) did not release grasp"
            );
            desk.clear();
        });
    }
}

impl Stage {
    fn step_cat(&mut self, desk: &mut Desk, now: f64) -> State {
        self.step_cat_with_idle(desk, now, None)
    }

    fn step_cat_with_idle(&mut self, desk: &mut Desk, now: f64, idle: Option<IdleSample>) -> State {
        self.scene.with_cat(|resident| {
            let cat = resident.unwrap();
            self.snow.step_objects_with_cat(
                desk,
                ObjectLayer::Moving,
                &[],
                now,
                Some(0),
                Some(effects_render::cat::Play {
                    cat,
                    idle,
                    visit: &self.visit,
                    plow: &Plow::default(),
                }),
            );
            cat.state()
        })
    }

    fn cat_target(&self) -> CatTarget {
        self.scene
            .cat_hit_target(&self.snow, &[], &self.visit, &Plow::default())
            .unwrap()
    }

    /// The head, the chest and the hips on the screen.
    fn cat_parts(&self, target: &CatTarget) -> [[f64; 2]; 3] {
        self.scene
            .with_cat(|cat| testing::parts(cat.unwrap(), target))
    }
}
