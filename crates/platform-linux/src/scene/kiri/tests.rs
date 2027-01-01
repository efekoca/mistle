use super::*;
use crate::scene::{read_back, tests::painter};
use crate::vulkan::colour_range;
use effects_render::cat::testing;
use vk::{AccessFlags as Access, ImageLayout as Layout, PipelineStageFlags as Stage};

fn still(drawer: &Drawer, front: bool) -> Vec<u8> {
    let canvas = drawer.canvas.as_ref().unwrap();
    let picture = if front {
        canvas.front.as_ref().unwrap()
    } else {
        &canvas.picture
    };
    let image = picture.image.image;
    let size @ [width, height] = picture.target.size;
    let gpu = &drawer.gpu;
    let buffer = gpu.readback_buffer((width * height * 4) as usize).unwrap();
    gpu.run(|d, c| {
        drawer.record(d, c);
        let ready = [vk::ImageMemoryBarrier::default()
            .old_layout(Layout::SHADER_READ_ONLY_OPTIMAL)
            .new_layout(Layout::TRANSFER_SRC_OPTIMAL)
            .src_access_mask(Access::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(Access::TRANSFER_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(colour_range(1, 0..1))];
        // SAFETY: the resolve is complete, and the next pass discards the old layout.
        unsafe {
            d.cmd_pipeline_barrier(
                c,
                Stage::COLOR_ATTACHMENT_OUTPUT,
                Stage::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &ready,
            );
        }
        read_back(d, c, image, buffer.buffer, size);
    })
    .unwrap();
    let pixels = gpu.read(&buffer).to_vec();
    gpu.destroy_buffer(&buffer);
    pixels
}

#[test]
fn she_looks_the_same_on_every_system() {
    testing::require_cat_frames!();
    let Some(painter) = painter("Kiri") else {
        return;
    };
    for (system, software) in [("linux", false), ("linux-software", true)] {
        let pens = Rc::new(Pens::new(&painter.gpu, software).unwrap());
        look_alike(system, &pens, software);
    }
}

fn look_alike(system: &str, pens: &Rc<Pens>, software: bool) {
    let mut studio: Option<(effects_core::CatCoat, FrameSet, Drawer)> = None;
    let mut posed = Posed::new(software);
    let mut unused = Pen::ALL.to_vec();
    for likeness in testing::likenesses() {
        let coat = likeness.coat;
        let (_, frames, drawer) = match &mut studio {
            Some(s) if s.0 == coat => s,
            slot => {
                let frames = testing::load_coat(coat);
                let drawer = Drawer::new(pens, frames.mesh().unwrap()).unwrap();
                slot.insert((coat, frames, drawer))
            }
        };
        frames.still(likeness.pose, likeness.density, &mut posed);
        drawer.prepare(likeness.density, &posed).unwrap();
        let picture = still(drawer, likeness.before_ball);
        let size = pixels(likeness.density).map(|n| n as usize);
        likeness.check(system, &picture, size, false, software);
        for (pen, _) in posed.strokes(likeness.before_ball) {
            unused.retain(|&p| p != pen);
        }
    }
    assert_eq!(unused, [Pen::Shade]);
}

#[test]
fn a_still_cat_keeps_her_picture_until_its_density_changes() {
    use crate::scene::{Frame, Look, Scene};
    use effects_core::{ObjectLayer, cat::CatTiming, objects::Desk, plow::Plow, visit::Visit};
    use effects_render::{Snow, atlas::CozyBox, cat::Play};

    let Some(painter) = painter("Kiri's size") else {
        return;
    };
    let mut scene = Scene::new(&painter).unwrap();
    let mut snow = Snow::new(480., 320., effects_core::DENSITIES[0].1, 30.);
    snow.set_power_scale(0.);
    let mut desk = Desk::new(480., 320., &[]);
    let mut cat = Cat::sized(1, &snow, CatTiming::default(), 0.8);
    cat.set_frames(Some(testing::fixture_frames()));
    let mut previous = 0;
    for (time, size) in [(0., 0.8), (1. / 30., 2.)] {
        cat.set_size(size);
        let play = Play {
            cat: &mut cat,
            idle: None,
            visit: &Visit::default(),
            plow: &Plow::default(),
        };
        snow.step_objects_with_cat(&mut desk, ObjectLayer::Behind, &[], time, None, Some(play));
        snow.step(&[], &[]);
        cat.sync_window_surface(&snow);
        assert_eq!(desk.cat_size(), size);
        for scale in [1, 2, 2] {
            let frame = Frame {
                cat: Some(Look {
                    cat: &mut cat,
                    bed: None,
                }),
                cozy_box: Some(CozyBox::new([240., 320.], desk.cat_size(), false, false)),
                ..Frame::from(snow.params())
            };
            let picture = scene.picture([480 * scale, 320 * scale], frame).unwrap();
            if scale == 1 {
                let area = picture.chunks_exact(4).filter(|p| p[3] > 128).count();
                assert!(area > previous * 2);
                previous = area;
            }
            assert!(cat.visible().unwrap().mesh().is_none());
            let portrait = scene.portrait.as_mut().unwrap();
            let canvas = portrait.drawer.canvas.as_ref().unwrap();
            assert_eq!(
                canvas.picture.target.size,
                pixels(2. * scale as f32 * size as f32)
            );
            assert!(portrait.prepare(&cat, scale as f32).unwrap());
            assert!(!portrait.changed && portrait.upload.is_none());
            if scale == 2 {
                let mut next = Scene::new(&painter).unwrap();
                next.take_cat(&mut scene).unwrap();
                scene = next;
            }
        }
    }
}
