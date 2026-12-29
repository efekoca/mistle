//! Draws the light that moves over a still wallpaper, and the geese.

use std::cell::OnceCell;
use std::rc::Rc;

use ash::vk;
use effects_core::wallpaper::motion::UNIFORM_FLOATS;
use effects_core::wallpaper::skein;
use effects_render::motion::{SHADERS, SKEIN, Strips, dimmed, strips};

use crate::scene::{Painter, Target, begin};
use crate::vulkan::{Buffer, Pipeline, Resource, Result};

const _: () = assert!(UNIFORM_FLOATS == skein::UNIFORM_FLOATS);

/// A pipeline with what it reads: the uniforms as they are, and dimmed.
type Made = (Pipeline, [Vec<vk::DescriptorSet>; 2]);

/// One for all screens, as every picture is done before the next one starts.
pub struct Motion {
    painter: Rc<Painter>,
    uniforms: [Buffer; 2],
    pool: vk::DescriptorPool,
    /// By `SHADERS`, made when first drawn.
    made: [OnceCell<Made>; SHADERS.len()],
}

impl Motion {
    pub fn new(painter: &Rc<Painter>) -> Result<Self> {
        let gpu = &painter.gpu;
        let bytes = size_of::<[f32; UNIFORM_FLOATS]>();
        let uniforms = || gpu.buffer(bytes, vk::BufferUsageFlags::UNIFORM_BUFFER);
        Ok(Self {
            uniforms: [uniforms()?, uniforms()?],
            pool: gpu.descriptor_pool(2 * SHADERS.len() as u32)?,
            made: Default::default(),
            painter: painter.clone(),
        })
    }

    fn made(&self, shaders: usize) -> Result<&Made> {
        if let Some(made) = self.made[shaders].get() {
            return Ok(made);
        }
        let painter = &self.painter;
        let [vs, fs] = SHADERS[shaders];
        let pipeline = painter.graphics(vs, fs)?;
        let sets = |uniforms: &Buffer| {
            let read = |_| Resource::Buffer(uniforms.buffer);
            painter.gpu.bind(self.pool, &pipeline, &read)
        };
        let sets = [sets(&self.uniforms[0])?, sets(&self.uniforms[1])?];
        Ok(self.made[shaders].get_or_init(|| (pipeline, sets)))
    }

    /// The light of a scene; `details` is how far its details have come, from 0 to 1.
    pub fn light(
        &self,
        target: &Target,
        uniforms: &[f32; UNIFORM_FLOATS],
        details: f32,
    ) -> Result<()> {
        self.draw(
            target,
            [*uniforms, dimmed(*uniforms, details)],
            &strips(uniforms, details),
        )
    }

    pub fn geese(&self, target: &Target, uniforms: &[f32; UNIFORM_FLOATS]) -> Result<()> {
        let birds = Strips {
            shaders: SKEIN,
            vertices: 4,
            instances: uniforms[15] as u32,
            dimmed: false,
        };
        self.draw(target, [*uniforms; 2], &[birds])
    }

    fn draw(
        &self,
        target: &Target,
        uniforms: [[f32; UNIFORM_FLOATS]; 2],
        strips: &[Strips],
    ) -> Result<()> {
        let gpu = &self.painter.gpu;
        for (buffer, values) in self.uniforms.iter().zip(&uniforms) {
            gpu.write(buffer, 0, bytemuck::bytes_of(values));
        }
        let strips = strips
            .iter()
            .map(|strips| Ok((self.made(strips.shaders)?, strips)))
            .collect::<Result<Vec<_>>>()?;
        gpu.run_between(target.between, |d, c| {
            begin(d, c, target);
            for ((pipeline, sets), strips) in strips {
                let (point, sets) = (pipeline.bind_point, &sets[usize::from(strips.dimmed)]);
                // SAFETY: `c` is recording and every handle belongs to this device.
                unsafe {
                    d.cmd_bind_pipeline(c, point, pipeline.pipeline);
                    d.cmd_bind_descriptor_sets(c, point, pipeline.layout, 0, sets, &[]);
                    d.cmd_draw(c, strips.vertices, strips.instances, 0, 0);
                }
            }
            // SAFETY: as above.
            unsafe { d.cmd_end_render_pass(c) };
        })
    }
}

impl Drop for Motion {
    fn drop(&mut self) {
        let gpu = &self.painter.gpu;
        for (pipeline, _) in self.made.iter().filter_map(OnceCell::get) {
            gpu.destroy_pipeline(pipeline);
        }
        for buffer in &self.uniforms {
            gpu.destroy_buffer(buffer);
        }
        // SAFETY: `run_between` waits for the GPU, so nothing uses the pool any more.
        unsafe { gpu.device.destroy_descriptor_pool(self.pool, None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::MotionLevel;
    use effects_core::wallpaper::motion::{MotionClock, motion_uniforms};
    use effects_core::wallpaper::skein::{Sky, Watch};
    use effects_core::wallpaper::{Light, MotionScene};
    use effects_render::motion::artwork;

    use crate::scene::tests::{painter, write_png_of};

    const SCREEN: [u32; 2] = [960, 540];
    const DRAWING: [u32; 2] = [3840, 2160];

    /// Bytes B, G, R, A, premultiplied.
    fn light(motion: &Motion, scene: MotionScene, minute: u16, seconds: f64) -> Vec<u8> {
        let level = MotionLevel::Vivid;
        let start = MotionClock::sample(None, seconds - 2.0, level, 1, true);
        let clock = MotionClock::sample(Some(start), seconds, level, 1, true);
        let art = artwork(SCREEN, DRAWING);
        let uniforms = motion_uniforms(art, scene, Light::at(minute), seconds, &clock, false);
        let draw = |target: &Target| motion.light(target, &uniforms, 1.0);
        motion.painter.picture(SCREEN, draw).unwrap()
    }

    fn covered(picture: &[u8]) -> f64 {
        let pixels = picture.chunks_exact(4);
        let count = pixels.len() as f64;
        pixels.filter(|p| p[3] > 2).count() as f64 / count
    }

    /// The part that shines green, as only the aurora does.
    fn green(picture: &[u8]) -> f64 {
        let pixels = picture.chunks_exact(4);
        let count = pixels.len() as f64;
        let shines = |p: &&[u8]| p[1] > p[0].max(p[2]).saturating_add(4);
        pixels.filter(shines).count() as f64 / count
    }

    #[test]
    fn every_scene_moves_at_night_and_the_aurora_rests_by_day() {
        let Some(painter) = painter("light") else {
            return;
        };
        let motion = Motion::new(&painter).unwrap();
        use MotionScene::*;
        for scene in [AuroraFjord, AlpineVillage, PineValley, LanternBridge] {
            let night = light(&motion, scene, 0, 30.0);
            let covered_part = covered(&night);
            assert!(
                (0.002..0.9).contains(&covered_part),
                "{scene:?}: {covered_part}"
            );
            assert_ne!(night, light(&motion, scene, 0, 34.0), "{scene:?} stands");
            // Premultiplied: no colour above its alpha.
            let bright = |p: &[u8]| p[..3].iter().all(|&c| c <= p[3].saturating_add(1));
            assert!(night.chunks_exact(4).all(bright), "{scene:?}");
            let day = light(&motion, scene, 780, 30.0);
            for (picture, hour) in [(&night, "night"), (&day, "day")] {
                let (covers, green) = (covered(picture), green(picture));
                println!("{scene:?} by {hour}: covers {covers:.4}, green {green:.4}");
                write_png_of(
                    SCREEN,
                    picture,
                    &format!("linux_light_{scene:?}_{hour}.png"),
                );
            }
            assert_eq!(green(&night) > 0.01, scene == AuroraFjord, "{scene:?}");
            assert_eq!(green(&day), 0.0, "{scene:?}");
        }
    }

    #[test]
    fn geese_cross_their_strip_of_the_sky() {
        let Some(painter) = painter("geese") else {
            return;
        };
        let motion = Motion::new(&painter).unwrap();
        let screen = SCREEN.map(|n| n as f32);
        let mut watch = Watch::default();
        let mut at = |now| match watch.look(now, artwork(SCREEN, DRAWING), screen, 1.0, false) {
            Sky::Frame(strip, uniforms) => {
                let size = [SCREEN[0], strip.height as u32];
                let picture = painter
                    .picture(size, |target| motion.geese(target, &uniforms))
                    .unwrap();
                covered(&picture)
            }
            sky => panic!("{sky:?}"),
        };
        assert_eq!(at(0.0), 0.0, "the leader starts beyond the edge");
        let part = at(8.0);
        assert!((0.0005..0.2).contains(&part), "{part}");
    }
}
