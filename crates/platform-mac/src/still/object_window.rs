use super::*;
use effects_core::tree::Tree;

#[test]
fn only_active_objects_cross_windows_and_none_cross_the_dock() {
    let (w, h) = (320., 240.);
    let desk = Desk::new(
        w,
        h,
        &[
            Saved {
                x: 48.,
                radii: vec![40.],
            },
            Saved {
                x: 144.,
                radii: vec![40., 26., 16.],
            },
        ],
    );
    let window = Window {
        frame: Rect::new(0., 16., w, h - 16.),
        ..WINDOW
    };
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let target = Target::new(&device, CGSize::new(w * SCALE, h * SCALE), SCALE);
    let scene = Scene::new(&device);
    let tree = Tree {
        enabled: true,
        ..Tree::default()
    };
    scene.set_tree(tree, Some([240., h]), 1., 0., true);
    let mut snow = Snow::new(w as f32, h as f32, DENSITIES[0].1, 30.);
    snow.set_power_scale(0.);

    let mut draw = |active, dock, fade| {
        snow.set_dock(dock);
        snow.set_objects(desk.balls(), None);
        if let Some((balls, tree)) = active {
            snow.set_foreground(balls, tree);
        }
        let mut p = *snow.step(&[window], &[]);
        p.fade = fade;
        p.fade_rect = [0., 0., w as f32, h as f32];
        assert!(target.present(|texture| scene.render(&queue, texture, &p, &[])));
        let done = queue.commandBuffer().unwrap();
        done.commit();
        done.waitUntilCompleted();
        let (width, bgra) = target.front_pixels();
        let image = Image { width, bgra };
        // Ball, snowman from base to head, tree. The last two probes sit under Dock icons.
        let objects = [
            (48., 200.),
            (144., 200.),
            (144., 138.),
            (144., 98.),
            (240., 140.),
        ];
        let alpha = |(x, y)| image.pixel(x, y)[3];
        (objects.map(alpha), [(48., 224.), (240., 234.)].map(alpha))
    };

    let ball = Some((1, false));
    let upper_stack = Some((0b1100, false));
    let tree = Some((0, true));
    assert_eq!(draw(ball, None, 0.), ([255, 0, 0, 0, 0], [255, 0]));
    assert_eq!(draw(None, None, 0.), ([0; 5], [0; 2]));
    assert_eq!(draw(upper_stack, None, 0.), ([0, 0, 255, 255, 0], [0; 2]));
    assert_eq!(draw(tree, None, 0.), ([0, 0, 0, 0, 255], [0, 255]));
    assert_eq!(draw(None, None, 0.), ([0; 5], [0; 2]));

    let dock = Some(Rect::new(8., 208., 304., 32.));
    for fade in [0., 1.] {
        assert_eq!(draw(ball, dock, fade), ([255, 0, 0, 0, 0], [0; 2]));
        assert_eq!(draw(tree, dock, fade), ([0, 0, 0, 0, 255], [0; 2]));
    }
}
