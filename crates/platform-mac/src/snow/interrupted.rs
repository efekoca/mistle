use super::*;
use crate::overlay::Target;
use effects_core::{DENSITIES, Rect, Window};
use effects_render::Snow;
use objc2_core_foundation::CGSize;
use objc2_metal::MTLCreateSystemDefaultDevice;

#[test]
fn resuming_keeps_old_tracks_and_replays_only_the_scoop_and_window_copy() {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let target = Target::new(&device, CGSize::new(256., 160.), 1.);
    let mut snow = Snow::new(256., 160., DENSITIES[0].1, 30.);
    snow.set_power_scale(0.);
    let scene = Scene::new(&device);
    let draw = |params: &Params, copies: &[(Buffer, usize, usize)]| {
        assert!(target.present(|texture| scene.render(&queue, texture, params, copies)));
        let end = queue.commandBuffer().unwrap();
        end.commit();
        end.waitUntilCompleted();
        target.front_pixels().1
    };
    let bed = [4 * 256u32; COLS];
    let pile = unsafe {
        device.newBufferWithBytes_length_options(
            NonNull::from(&bed).cast(),
            size_of_val(&bed),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .unwrap();
    snow.set_tire(Some([16., 48.]), false);
    let before = draw(snow.step(&[], &[]), &[(pile.clone(), 0, 0)]);

    let windows = [Window {
        id: 7,
        frame: Rect::new(32., 52., 192., 72.),
        seen: 0.,
    }];
    snow.adopt(7);
    snow.set_objects(std::iter::empty(), Some([208., 240.]));
    snow.set_tire(Some([76., 100.]), false);
    snow.set_plow(Some([124., 132.]), false);
    let mut step = *snow.step(&windows, &[]);
    // Exercise both events in disjoint stretches of the same interrupted step.
    step.boots = [156.2, 170., 0.5, 1.];
    step.foot_load = 1.;
    step.foot_x = 170.;
    step.paw_prints[0] = [184., 1., 0., 0.];
    let copies = vec![(pile, 0, snow.adopted()[0].1)];
    assert!(!target.present_if(|texture| scene.render_while(
        &queue,
        texture,
        &step,
        &copies,
        || false
    )));
    snow.set_tire(None, false);
    snow.set_plow(None, false);
    snow.set_visit(None);
    snow.set_objects(std::iter::empty(), None);
    assert!(scene.scoop_writer.take().is_none());
    assert!(!scene.resume(&queue, || false, || (*snow.params(), copies.clone())));
    assert!(scene.scoop_writer.take().is_none());
    assert!(scene.resume(&queue, || true, || (*snow.params(), copies)));
    let after = draw(snow.step(&windows, &[]), &[]);

    assert!(scene.scooped() > 0);
    assert_eq!(scene.scooped(), 0);
    assert!(after[(50 * 256 + 128) * 4 + 3] > 0, "missing window pile");
    let changed = |x: std::ops::Range<usize>| {
        (148..160).any(|y| {
            let span = (y * 256 + x.start) * 4..(y * 256 + x.end) * 4;
            before[span.clone()] != after[span]
        })
    };
    assert!(!changed(0..64), "lost the earlier tread");
    assert_eq!(
        [changed(64..112), changed(112..152), changed(152..192)],
        [false; 3],
        "replayed tire, blade or footprint"
    );
}
