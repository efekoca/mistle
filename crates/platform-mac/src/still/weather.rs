//! The sky while snowfall is switched off and on, and under automatic weather.

use std::io::Write;

use effects_core::Density;
use effects_core::weather::Automatic;

use super::*;

const DENSITY: Density = DENSITIES[2].1;
const OFF: Density = Density {
    flakes: 0,
    ..DENSITY
};

struct Sky {
    queue: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    scene: Scene,
    snow: Snow,
}

impl Sky {
    fn new(width: f32, height: f32) -> Self {
        let device = MTLCreateSystemDefaultDevice().expect("Metal device");
        let size = CGSize::new(f64::from(width) * SCALE, f64::from(height) * SCALE);
        Self {
            queue: device.newCommandQueue().expect("command queue"),
            target: Target::new(&device, size, SCALE),
            scene: Scene::new(&device),
            snow: Snow::new(width, height, DENSITY, 30.0),
        }
    }

    fn frame(&mut self) -> Vec<u8> {
        let params = self.snow.step(&[], &[]);
        assert!(
            self.target
                .present(|tex| self.scene.render(&self.queue, tex, params, &[]))
        );
        let done = self.queue.commandBuffer().expect("command buffer");
        done.commit();
        done.waitUntilCompleted();
        self.target.front_pixels().1
    }

    /// The flakes' summed opacity, clear of the pile on the floor.
    fn light(&mut self) -> f64 {
        let air = (WIDTH as f64 * SCALE * (HEIGHT as f64 - 30.0) * SCALE) as usize * 4;
        let frame = self.frame();
        frame[..air]
            .chunks_exact(4)
            .map(|px| f64::from(px[3]))
            .sum()
    }
}

#[test]
fn switching_snowfall_off_and_on_never_makes_the_sky_jump() {
    let mut sky = Sky::new(WIDTH, HEIGHT);
    let steady = (0..20).map(|_| sky.light()).last().unwrap();
    for (density, from, to) in [(OFF, steady, 0.0), (DENSITY, 0.0, steady)] {
        sky.snow.ease_density(density);
        let mut last = from;
        for _ in 0..40 {
            let light = sky.light();
            let jump = (light - last).abs() / steady;
            assert!(jump < 0.06, "{jump:.3} of the snow in one frame");
            last = light;
        }
        // The few large foreground flakes make the total wander.
        let off = (last - to).abs() / steady;
        assert!(off < 0.15, "ends {off:.3} away from the density asked for");
    }
}

/// Raw frames for a preview: snowfall off and on, then an hour of automatic weather in 40 seconds.
#[test]
#[ignore]
fn weather_film() {
    let path = std::env::var_os("MISTLE_WEATHER_FRAMES").expect("MISTLE_WEATHER_FRAMES");
    let mut file = std::fs::File::create(path).unwrap();
    let mut sky = Sky::new(960.0, 540.0);
    for _ in 0..300 {
        sky.frame();
    }
    for frame in 0..270 {
        match frame {
            60 => sky.snow.ease_density(OFF),
            165 => sky.snow.ease_density(DENSITY),
            _ => {}
        }
        file.write_all(&sky.frame()).unwrap();
    }
    let weather = Automatic::new(0.0, 11);
    for frame in 0..1200 {
        let now = weather.at(f64::from(frame) * 3.0);
        sky.snow.ease_density(now.density);
        sky.snow.set_wind(now.wind);
        file.write_all(&sky.frame()).unwrap();
    }
}
