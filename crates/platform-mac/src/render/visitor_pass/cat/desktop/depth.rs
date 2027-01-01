//! What the cat stands in front of, and what may pass in front of her.
use super::*;
use effects_core::objects::Saved;
use effects_core::visitor::{Motion, Petting, sample};
use effects_core::{SnowmanStyle, plow::Pose, tree::Tree};
use effects_render::shatter::{ClumpGpu, ShatterClumps, ShatterFrame};

const W: usize = 256;
const H: usize = 176;
const SNOW: u32 = 6;

struct Scene {
    stage: Stage,
    scale: usize,
    x: f64,
    base: f64,
    /// The cat alone in the snow, and the pixels she fills completely.
    alone: Vec<u8>,
    solid: Vec<usize>,
}

impl Scene {
    fn new(scale: usize, dock: Option<Rect>) -> Self {
        let mut stage = Stage::new([W, H], scale, 30, dock);
        resident(&stage, CatCoat::Black, CatTiming::default());
        stage.step_cat(&mut Desk::new(W as f64, H as f64, &[]), 0.);
        stage.snow.step(&[], &[]);
        let anchor = stage
            .scene
            .with_cat(|cat| cat.unwrap().drawing.uniforms.anchor);
        let mut scene = Self {
            stage,
            scale,
            x: f64::from(anchor[0]),
            base: f64::from(anchor[1]),
            alone: Vec::new(),
            solid: Vec::new(),
        };
        scene.alone = scene.draw();
        // The same bed lifts her here, but doesn't cover her paws.
        let stage = &scene.stage;
        assert!(stage.target.present(|texture| stage.scene.test_cat_layer(
            &stage.queue,
            texture,
            stage.snow.params()
        )));
        let layer = stage.target.front_pixels().1;
        scene.solid = (0..layer.len() / 4)
            .filter(|i| layer[4 * i + 3] == 255)
            .collect();
        assert!(scene.solid.len() > 600 * scale * scale);
        scene
    }

    fn draw(&self) -> Vec<u8> {
        let stage = &self.stage;
        let mut pile = stage.pile([SNOW * 256; COLS]);
        if stage.dock.is_some() {
            pile = stage.pile(stage.dock_bed(SNOW * 256));
        }
        assert!(stage.target.present(|texture| stage.scene.render(
            &stage.queue,
            texture,
            stage.snow.params(),
            &[pile],
        )));
        stage.target.front_pixels().1
    }

    /// How many of the cat's solid pixels differ from `reference`.
    fn changed(&self, pixels: &[u8], reference: &[u8]) -> usize {
        self.solid
            .iter()
            .filter(|&&i| {
                let at = 4 * i..4 * i + 4;
                pixels[at.clone()]
                    .iter()
                    .zip(&reference[at])
                    .any(|(a, b)| a.abs_diff(*b) > 3)
            })
            .count()
    }

    /// Something drawn by `set` would hide the cat, but she stays whole.
    fn stays_whole(&self, name: &str, set: impl Fn(&Stage), unset: impl Fn(&Stage)) {
        set(&self.stage);
        let both = self.draw();
        assert_ne!(both, self.alone, "{name} isn't there");
        assert_eq!(self.changed(&both, &self.alone), 0, "{name} hides her");
        unset(&self.stage);
        assert!(self.draw() == self.alone);
    }
}

fn clump(x: f64, y: f64) -> ShatterClumps {
    let mut clumps = ShatterClumps {
        count: 1,
        ..Default::default()
    };
    clumps.items[0] = ClumpGpu {
        pos_axes: [x as f32, y as f32, 9., 9.],
        shape: [0., 0.3, 0.3, 1.],
        flags: [0, 1, 0, 0],
    };
    clumps
}

#[test]
fn nothing_that_stands_on_the_snow_hides_the_cat() {
    let _ = testing::require_cat_frames!();
    let shelf = Rect::new(8., 128., 240., 48.);
    for (scale, dock) in [(1, None), (2, None), (2, Some(shelf))] {
        let scene = Scene::new(scale, dock);
        let [x, base] = [scene.x, scene.base];
        let tree = Tree {
            enabled: true,
            ..Tree::default()
        };
        scene.stays_whole(
            "The tree",
            |s| s.scene.set_tree(tree, Some([x, base]), 0.8, 0., true),
            |s| s.scene.set_tree(tree, None, 0.8, 0., true),
        );
        let pose = Pose {
            anchor: [x as f32 + 10., base as f32],
            clip: [0., W as f32],
            wheel: 0.,
            lift: 0.,
            bob: 0.,
            beacon: 1.,
            opacity: 1.,
            reduced: false,
        };
        scene.stays_whole(
            "The snowplow",
            |s| s.scene.set_plow(Some(pose)),
            |s| s.scene.set_plow(None),
        );
        let chunks = clump(x, base - 24.);
        scene.stays_whole(
            "A broken snowman",
            |s| {
                s.scene.set_shatter(ShatterFrame {
                    chunks: Some(&chunks),
                    ..Default::default()
                })
            },
            |s| s.scene.set_shatter(ShatterFrame::default()),
        );
    }
}

#[test]
fn what_stands_beside_the_cat_is_in_the_same_snow() {
    let _ = testing::require_cat_frames!();
    let shelf = Rect::new(8., 128., 240., 48.);
    for (scale, dock) in [(1, None), (2, None), (2, Some(shelf))] {
        let mut scene = Scene::new(scale, dock);
        let at = Some([128., scene.base]);
        let tree = Tree {
            enabled: true,
            ..Tree::default()
        };
        let surface = (scene.base as usize - SNOW as usize) * scale;
        let row = 4 * W * scale;
        scene.stage.snow.set_over_dock([dock.is_some(); 2]);
        for (name, set) in [
            (
                "The tree",
                &(|s: &Scene, at| s.stage.scene.set_tree(tree, at, 0.6, 0., true))
                    as &dyn Fn(&Scene, Option<[f64; 2]>),
            ),
            ("The box", &|s, at| {
                s.stage.scene.set_cozy_box(at, false, false)
            }),
        ] {
            set(&scene, at);
            let both = scene.draw();
            let rows = |from: usize, to: usize| row * from..row * to;
            let above = rows(surface - 8 * scale, surface - 4 * scale);
            assert!(both[above.clone()] != scene.alone[above], "{name}");
            let below = rows(surface + 2 * scale, scene.base as usize * scale);
            assert!(
                both[below.clone()] == scene.alone[below],
                "{name} stands before the snow"
            );
            set(&scene, None);
        }
    }
}

#[test]
fn hesper_reaches_around_the_cat() {
    let _ = testing::require_cat_frames!();
    for scale in [1, 2] {
        let scene = Scene::new(scale, None);
        let anchor = [scene.x as f32 - 55., scene.base as f32];
        let clip = [0., W as f32];
        let petting = Petting {
            approach: 5.,
            stroke: 0.5,
            crown: [63., -30.],
            ground: 0.,
            breath: 0.,
        };
        let whole = sample(Motion::Pet(petting), false);
        let mut sleeve = whole;
        sleeve.parts.iter_mut().for_each(|part| part.opacity = 0.);
        let leave = |s: &Stage| s.scene.set_visitor(None, anchor, clip);
        scene.stays_whole(
            "The sleeve",
            |s| s.scene.set_visitor(Some(sleeve), anchor, clip),
            leave,
        );
        scene.stage.scene.set_visitor(Some(whole), anchor, clip);
        assert!(scene.changed(&scene.draw(), &scene.alone) > 40 * scale * scale);
    }
}

#[test]
fn a_snowman_stands_behind_the_cat_until_someone_picks_it_up() {
    let _ = testing::require_cat_frames!();
    for style in [SnowmanStyle::Plain, SnowmanStyle::TopHat] {
        let mut scene = Scene::new(2, None);
        let x = scene.x;
        let snowman = Saved {
            x,
            radii: vec![22., 16.],
        };
        let mut desk = Desk::new(W as f64, H as f64, &[snowman]);
        desk.step(1. / 30.);
        let place = |scene: &mut Scene, desk: &mut Desk| {
            scene.stage.snow.set_desktop(desk, ObjectLayer::Behind);
            scene.stage.scene.set_snowmen(desk.snowman_heads(), style);
            scene.stage.snow.step(&[], &[]);
            scene.draw()
        };
        let behind = place(&mut scene, &mut desk);
        assert_ne!(behind, scene.alone);
        assert_eq!(scene.changed(&behind, &scene.alone), 0, "{style:?}");

        // In the user's hand and clear of her it comes to the front, and goes back once it stands
        // again.
        let ball = desk.balls().next().unwrap();
        assert!(desk.grab([ball.x, ball.y], 0.));
        desk.drag([ball.x, ball.y - 12.], 0.1);
        desk.sort_around(None);
        let held = place(&mut scene, &mut desk);
        assert!(
            scene.changed(&held, &scene.alone) > scene.solid.len() / 4,
            "{style:?} is held behind her"
        );
        desk.drag([ball.x, ball.y], 0.2);
        desk.release(1.);
        for _ in 0..30 {
            desk.step(1. / 30.);
        }
        desk.sort_around(None);
        assert!(place(&mut scene, &mut desk) == behind);
    }
}

#[test]
fn snow_in_flight_passes_in_front_of_the_cat() {
    let _ = testing::require_cat_frames!();
    let scene = Scene::new(2, None);
    let clumps = clump(scene.x, scene.base - 24.);
    scene.stage.scene.set_shatter(ShatterFrame {
        clumps: Some(&clumps),
        ..Default::default()
    });
    let hit = scene.draw();
    assert!(scene.changed(&hit, &scene.alone) > 40 * scene.scale * scene.scale);
}

#[test]
fn the_snow_on_a_window_lies_in_front_of_a_cat_behind_it() {
    let _ = testing::require_cat_frames!();
    let mut scene = Scene::new(2, None);
    let window = Window {
        id: 7,
        frame: Rect::new(0., scene.base - 30., W as f64, 60.),
        seen: 0.,
    };
    let edge = (scene.base - 30.) as usize * scene.scale;
    let width = W * scene.scale;
    // The band of the window's own snow, just above its edge.
    let band = |solid: &[usize]| -> Vec<usize> {
        let rows = edge - 4 * scene.scale..edge - scene.scale;
        let inside = solid.iter().filter(|&&i| rows.contains(&(i / width)));
        inside.copied().collect()
    };
    let band = band(&scene.solid);
    assert!(band.len() > 100);
    for (layer, covered) in [(ObjectLayer::Behind, true), (ObjectLayer::Front, false)] {
        let mut desk = Desk::new(W as f64, H as f64, &[]);
        scene.stage.snow.set_desktop(&mut desk, layer);
        // The window's first frame clears its slot.
        for _ in 0..2 {
            scene.stage.snow.step(&[window], &[]);
        }
        let stage = &scene.stage;
        let surfaces = &stage.snow.params().surface;
        let mut pile = stage.pile([SNOW * 256; COLS]);
        pile.2 = (1..DOCK).find(|&s| surfaces[s].width > 0.).unwrap();
        assert!(stage.target.present(|texture| stage.scene.render(
            &stage.queue,
            texture,
            stage.snow.params(),
            &[pile],
        )));
        let pixels = stage.target.front_pixels().1;
        let white = band
            .iter()
            .filter(|&&i| pixels[4 * i..4 * i + 3].iter().all(|&c| c > 170))
            .count();
        assert!(
            if covered {
                white == band.len()
            } else {
                white < band.len() / 4
            },
            "{layer:?}: {white} of {}",
            band.len()
        );
    }
}
