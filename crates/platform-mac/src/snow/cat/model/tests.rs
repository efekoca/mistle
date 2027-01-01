use super::*;
use effects_core::CatCoat;
use effects_render::cat::{FrameSet, model::SIZE, testing};
use std::time::Instant;

pub(in crate::snow) struct Studio {
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    drawer: Drawer,
    frames: FrameSet,
    posed: Posed,
}

impl Studio {
    pub(in crate::snow) fn new(coat: CatCoat) -> Self {
        let device = objc2_metal::MTLCreateSystemDefaultDevice().unwrap();
        let frames = testing::load_coat(coat);
        Self {
            queue: device.newCommandQueue().unwrap(),
            drawer: Drawer::new(&device, frames.mesh().unwrap()).unwrap(),
            frames,
            posed: Posed::default(),
        }
    }

    fn draw(&mut self, pose: (&'static str, f64), density: f32) -> (Commands, f32) {
        let shift = self.frames.still(pose, density, &mut self.posed);
        if self.drawer.upside_down {
            self.posed.turn_over();
        }
        let commands = self.queue.commandBuffer().unwrap();
        self.drawer.draw(&commands, density, &self.posed).unwrap();
        (commands, shift)
    }

    /// All of her, or what of her is before the ball in her lap: premultiplied BGRA, its size and the
    /// pixel at her anchor.
    pub(in crate::snow) fn still(
        &mut self,
        pose: (&'static str, f64),
        density: f32,
        before_ball: bool,
    ) -> (Vec<u8>, [usize; 2], [f32; 2]) {
        let (commands, shift) = self.draw(pose, density);
        let (picture, front) = self.drawer.pictures().unwrap();
        let from = if before_ball { front.unwrap() } else { picture };
        let size @ [width, height] = [from.width(), from.height()];
        let buffer = shared_buffer(&self.queue.device(), width * height * 4).unwrap();
        let blit = commands.blitCommandEncoder().unwrap();
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                from,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
                MTLSize { width, height, depth: 1 },
                &buffer,
                0,
                width * 4,
                width * height * 4,
            );
        }
        blit.endEncoding();
        finish(&commands);
        let bytes = buffer.contents().cast::<u8>();
        let pixels =
            unsafe { std::slice::from_raw_parts(bytes.as_ptr(), width * height * 4) }.to_vec();
        (
            pixels,
            size,
            [(0.5 * SIZE[0] + shift) * density, 55. * density],
        )
    }
}

fn finish(commands: &Commands) {
    commands.commit();
    commands.waitUntilCompleted();
    let done = commands.status() == MTLCommandBufferStatus::Completed;
    assert!(done, "{:?}", commands.error());
}

#[test]
fn she_looks_the_same_on_every_system() {
    testing::require_cat_frames!();
    let mut studio: Option<(CatCoat, Studio)> = None;
    let mut unused = Pen::ALL.to_vec();
    for likeness in testing::likenesses() {
        let coat = likeness.coat;
        let (_, studio) = match &mut studio {
            Some(s) if s.0 == coat => s,
            s => s.insert((coat, Studio::new(coat))),
        };
        let (pixels, size, _) = studio.still(likeness.pose, likeness.density, likeness.before_ball);
        likeness.check("mac", &pixels, size, false, false);
        let strokes = studio.posed.strokes(likeness.before_ball);
        strokes.for_each(|(pen, _)| unused.retain(|&p| p != pen));
    }
    assert_eq!(unused, [Pen::Shade], "the poses leave some pens out");
}

/// The app finds her by an outline that was made along with the file, not by what it draws.
#[test]
fn she_fills_the_outline_that_the_app_knows() {
    testing::require_cat_frames!();
    let mut studio = Studio::new(CatCoat::Ginger);
    let tracks: Vec<_> = studio.frames.tracks().collect();
    let mut poses = 0;
    for (track, count) in tracks {
        for i in (0..count).step_by(40) {
            let pose = (track, i as f64 / (count - 1).max(1) as f64);
            let (pixels, [width, _], _) = studio.still(pose, 2., false);
            let drawn = pixels.chunks_exact(4 * width).map(|row| {
                let fur = |p: &[u8]| p[3] >= 128 && p[..3] != [0; 3];
                let left = row.chunks_exact(4).position(fur);
                let right = row.chunks_exact(4).rposition(fur);
                left.zip(right).map_or([0; 2], |(a, b)| [a, b + 1])
            });
            let off = drawn
                .zip(studio.frames.outline(pose))
                .filter(|(a, b)| (0..2).any(|i| a[i].abs_diff(b[i]) > 1))
                .count();
            assert!(off <= 4, "{track} {i}: {off} rows");
            poses += 1;
        }
    }
    assert!(poses > 200);
}

#[test]
#[ignore = "measures what one pose costs"]
fn what_a_pose_costs() {
    testing::require_cat_frames!();
    let mut studio = Studio::new(CatCoat::Ginger);
    let device = studio.queue.device();
    let begun = Instant::now();
    studio.drawer = Drawer::new(&device, studio.frames.mesh().unwrap()).unwrap();
    println!("ready after {:?}", begun.elapsed());
    for density in [2., 3., 4., 6., 8.] {
        let mut encode = 0.;
        let mut gpu = Vec::new();
        for i in 0..243 {
            let begun = Instant::now();
            let (commands, _) = studio.draw(("walk", f64::from(i % 81) / 80.), density);
            let encoded = begun.elapsed().as_secs_f64();
            finish(&commands);
            if i >= 81 {
                encode += encoded;
                gpu.push(commands.GPUEndTime() - commands.GPUStartTime());
            }
        }
        gpu.sort_by(f64::total_cmp);
        println!(
            "{density} px/pt: {:.1} µs on the CPU, {:.3} ms on the GPU, 95% within {:.3} ms",
            1e6 * encode / gpu.len() as f64,
            1e3 * gpu[gpu.len() / 2],
            1e3 * gpu[gpu.len() * 95 / 100],
        );
    }
}
